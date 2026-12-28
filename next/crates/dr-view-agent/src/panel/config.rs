//! The composer's 「模型与推理」 menu (2026-12-03, the author: the model
//! and thinking pickers above the composer become 0.1's openable menu
//! entry, under the composer, space-between with the send button).
//!
//! 0.1's `AgentComposerConfig` (glass): a round glass button with the
//! dharma wheel, in a glass pill, opens a menu above it in two groups —
//! 模型: 「切换模型」 with the current model at its end, which opens the
//! models by provider (a row back returns); 推理: 「推理强度」, a dropdown.
//! 0.1's third group (项目记忆) stays where M30 put it, at the panel's top.
//! A local model has no reasoning setting: its 推理 group is not shown
//! (作者 2026-11-16, 甲). Only usable routes are offered; a run freezes its
//! choice when it starts, so choosing another model affects the next send.

use super::*;
use dr_agent::Provider;
use dr_ui::{
    components::{
        Align, Choice, IconButton, Menu, MenuItem, MenuWidth, Select, menu::section_label, overlay,
        scroll_y,
    },
    tokens::menu as m,
};
use gpui::{Bounds, MouseDownEvent, Pixels};

use crate::{
    connection::{PROVIDERS, Readiness, provider_name, thinking_levels},
    connection_view::thinking_label,
    local_view,
};

/// The entry: the round button's id (and its debug selector).
pub(super) const ENTRY: &str = "agent-composer-config";
/// Where the entry's pill was drawn: the menu stands above it.
pub(super) const ENTRY_BOUNDS: &str = "agent-composer-config-bounds";
/// The effort dropdown, whose open list is not a click outside the menu.
const EFFORT: &str = "agent-config-effort";
/// The effort field's width: a select is never narrower.
const EFFORT_WIDTH: f32 = 160.0;
/// The model list scrolls past this (0.1's menu stops at 360).
const MODELS_MAX_HEIGHT: f32 = 300.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum View {
    #[default]
    Main,
    Models,
}

#[derive(Default)]
pub(super) struct Config {
    pub open: bool,
    pub view: View,
}

/// One model the composer can run with.
struct Route {
    provider: Provider,
    /// Set for a local model only.
    server: Option<String>,
    model: String,
    label: String,
}

/// The models of one provider (or one local server), under its name.
struct Group {
    name: SharedString,
    routes: Vec<Route>,
}

/// The connected providers' models, then each local server's.
fn groups(state: &Connections) -> Vec<Group> {
    let mut groups: Vec<Group> = PROVIDERS
        .into_iter()
        .filter(|provider| state.readiness(*provider) == Readiness::Ready)
        .filter_map(|provider| {
            let routes: Vec<Route> = state
                .models(provider)
                .iter()
                .map(|model| Route {
                    provider,
                    server: None,
                    model: model.id.clone(),
                    label: model.short.clone(),
                })
                .collect();
            (!routes.is_empty()).then(|| Group {
                name: provider_name(provider).into(),
                routes,
            })
        })
        .collect();
    groups.extend(state.local_servers().iter().filter_map(|server| {
        let routes: Vec<Route> = server
            .models
            .iter()
            .map(|model| Route {
                provider: Provider::Local,
                server: Some(server.id.clone()),
                model: model.id.clone(),
                label: model.id.clone(),
            })
            .collect();
        (!routes.is_empty()).then(|| Group {
            name: server.label.clone().into(),
            routes,
        })
    }));
    groups
}

fn is_current(state: &Connections, route: &Route) -> bool {
    let preferences = state.preferences();
    route.provider == preferences.route.provider
        && route.model == preferences.route.model
        && (route.provider != Provider::Local || route.server == preferences.local_server)
}

impl AgentPanel {
    pub(super) fn toggle_config(&mut self, cx: &mut Context<Self>) {
        self.config = Config {
            open: !self.config.open,
            view: View::Main,
        };
        cx.notify();
    }

    pub(super) fn close_config(&mut self, cx: &mut Context<Self>) {
        if self.config.open {
            self.config = Config::default();
            cx.notify();
        }
    }

    /// 「切换模型」: the models, asked afresh of each connected provider
    /// (0.1 asks its catalogs when this list opens).
    fn show_models(&mut self, cx: &mut Context<Self>) {
        self.config.view = View::Models;
        self.ask_models(cx);
        cx.notify();
    }

    pub(super) fn ask_models(&mut self, cx: &mut Context<Self>) {
        self.connections.update(cx, |connections, cx| {
            for provider in PROVIDERS {
                connections.load_catalog(provider, cx);
            }
            connections.load_local_catalogs(cx);
        });
    }

    /// The entry under the composer, at its start; `None` while no model
    /// can be chosen (as the two pickers before it).
    pub(super) fn config_entry(
        &self,
        bounds: Entity<Option<Bounds<Pixels>>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if groups(self.connections.read(cx)).is_empty() {
            return None;
        }
        let panel = cx.entity();
        let button = IconButton::new(ENTRY, sand::Icon::DharmaWheel)
            .selected(self.config.open)
            .label(t(cx, k::config::ARIA))
            .tooltip(t(cx, k::config::TITLE))
            .on_click(move |_, _, cx| panel.update(cx, |panel, cx| panel.toggle_config(cx)));
        Some(
            div()
                .relative()
                .flex_none()
                .flex()
                .items_center()
                .child(overlay::probe(bounds))
                .child(button)
                .into_any_element(),
        )
    }

    /// The open menu, floated above the entry, its start lined up with the
    /// entry's (0.1's `top-start`).
    pub(super) fn config_menu(
        &self,
        bounds: Entity<Option<Bounds<Pixels>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.config.open {
            return None;
        }
        let anchor = (*bounds.read(cx))?;
        let theme = Theme::of(window, cx);
        let menu = match self.config.view {
            View::Main => self.config_main(&theme, cx),
            View::Models => self.config_models(&theme, cx),
        };
        let panel = cx.entity();
        let close = move |event: &MouseDownEvent, window: &mut Window, cx: &mut App| {
            // The entry toggles it itself; the effort's list floats apart.
            if anchor.contains(&event.position)
                || Select::open_list_contains(EFFORT, event.position, window, cx)
            {
                return;
            }
            panel.update(cx, |panel, cx| panel.close_config(cx));
        };
        // The effort's open list takes the first Esc itself.
        let escape = (!Select::is_open(EFFORT, window, cx)).then(|| {
            let close = cx.listener(|panel, _: &(), _, cx| panel.close_config(cx));
            overlay::escape("agent-config-esc", window, cx, close)
        });
        Some(
            float(
                Place::Above {
                    rect: anchor,
                    align: Align::Start,
                    gap: 6.0,
                },
                Layer::Popover,
                div()
                    .id("agent-config-float")
                    .occlude()
                    .on_mouse_down_out(close)
                    .children(escape)
                    .child(menu),
            )
            .into_any_element(),
        )
    }

    /// The model the next message goes to; `None` while none can be chosen.
    pub(super) fn model_name(&self, cx: &App) -> Option<String> {
        let state = self.connections.read(cx);
        let routes = groups(state);
        if routes.is_empty() {
            return None;
        }
        let current = routes
            .iter()
            .flat_map(|group| &group.routes)
            .find(|route| is_current(state, route))
            .map(|route| route.label.clone());
        // A saved model gone from the catalog is still named.
        Some(current.unwrap_or_else(|| state.preferences().route.model.clone()))
    }

    /// 「模型与推理」 as a page of a phone's card: how hard it thinks, and the
    /// models under their providers' names.
    pub(super) fn model_page(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let effort = local_view::has_reasoning(self.connections.read(cx));
        div()
            .pb(px(6.0))
            .flex()
            .flex_col()
            .when(effort, |el| {
                el.child(self.effort_row(theme, cx))
                    .child(dr_ui::components::menu::separator(theme.palette))
            })
            .child(self.models(div().flex().flex_col(), theme, cx))
            .into_any_element()
    }

    fn config_main(&self, theme: &Theme, cx: &mut Context<Self>) -> Menu {
        let state = self.connections.read(cx);
        let current =
            (self.model_name(cx)).unwrap_or_else(|| state.preferences().route.model.clone());
        let panel = cx.entity();
        let switch = MenuItem::plain("agent-config-switch-model", t(cx, k::config::SWITCH_MODEL))
            .opens()
            .on_click(move |_, _, cx| panel.update(cx, |panel, cx| panel.show_models(cx)));
        let switch = if current.is_empty() {
            switch
        } else {
            switch.trailing(current)
        };
        let mut menu = Menu::new("agent-config-menu")
            .width(MenuWidth::Wide)
            .section(t(cx, k::config::MODEL), theme)
            .item(switch);
        if local_view::has_reasoning(state) {
            menu = menu
                .separator(theme)
                .section(t(cx, k::config::REASONING), theme)
                .child(self.effort_row(theme, cx));
        }
        menu
    }

    /// 「推理强度」 and its dropdown, on one row of the menu.
    fn effort_row(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (p, s) = (theme.palette, theme.scale);
        let state = self.connections.read(cx);
        let busy = state.operation.is_some();
        let levels = state
            .selected_model()
            .map(thinking_levels)
            .unwrap_or_default();
        let thinking = state.preferences().route.thinking;
        let selected = levels
            .iter()
            .position(|level| *level == thinking)
            .unwrap_or(0);
        let choices = levels
            .iter()
            .map(|level| Choice::plain(thinking_label(*level, cx)))
            .collect();
        let connections = self.connections.clone();
        let select = Select::new(EFFORT, choices, selected);
        let select = match theme.touch() {
            // Over the card it is in.
            true => select.in_dialog(),
            false => select,
        };
        let select = select
            .disabled(busy || levels.is_empty())
            .on_change(move |index, _, cx| {
                if let Some(level) = levels.get(index) {
                    connections.update(cx, |connections, cx| {
                        connections.set_thinking(*level, cx);
                    });
                }
            });
        div()
            .debug_selector(|| "agent-config-effort-row".into())
            .mx(px(m::ROW_INSET))
            .min_h(px(s.menu_row))
            .px(px(m::ROW_PAD_X))
            .py(px(m::ROW_PAD_Y))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(m::ICON_GAP))
            .font_role(Role::Ui)
            .type_px(s.menu_text, s.menu_line)
            .text_color(p.ink(2).solid())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(text::wrapped(t(cx, k::config::EFFORT_LABEL))),
            )
            .child(div().flex_none().w(px(EFFORT_WIDTH)).child(select))
            .into_any_element()
    }

    /// `list` with every model that can be chosen in it.
    fn models<L: gpui::ParentElement>(
        &self,
        mut list: L,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> L {
        let (p, s) = (theme.palette, theme.scale);
        let state = self.connections.read(cx);
        let busy = state.operation.is_some();
        let groups = groups(state);
        let found = groups
            .iter()
            .flat_map(|group| &group.routes)
            .any(|route| is_current(state, route));
        if !found {
            list = list.child(
                div()
                    .px(px(m::ROW_INSET + m::ROW_PAD_X))
                    .pt(px(4.0))
                    .pb(px(2.0))
                    .font_role(Role::Ui)
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.ink(3).solid())
                    .child(text::wrapped(t(cx, k::config::MODEL_UNAVAILABLE))),
            );
        }
        for (index, group) in groups.into_iter().enumerate() {
            list = list.child(section_label(group.name, theme));
            for route in group.routes {
                let current = is_current(state, &route);
                let id = SharedString::from(format!("agent-config-model-{index}-{}", route.model));
                let (connections, panel) = (self.connections.clone(), cx.entity());
                list = list.child(
                    MenuItem::plain(id, route.label.clone())
                        .checked(current)
                        .disabled(busy)
                        .on_click(move |_, _, cx| {
                            connections.update(cx, |connections, cx| match &route.server {
                                Some(server) => {
                                    connections.select_local(server, &route.model, cx);
                                }
                                None => {
                                    connections.select_model(route.provider, &route.model, cx);
                                }
                            });
                            panel.update(cx, |panel, cx| {
                                panel.config.view = View::Main;
                                cx.notify();
                            });
                        }),
                );
            }
        }
        list
    }

    fn config_models(&self, theme: &Theme, cx: &mut Context<Self>) -> Menu {
        let list = scroll_y("agent-config-models")
            .debug_selector(|| "agent-config-models".into())
            .max_h(px(MODELS_MAX_HEIGHT))
            .flex()
            .flex_col();
        let list = self.models(list, theme, cx);
        let panel = cx.entity();
        Menu::new("agent-config-menu")
            .width(MenuWidth::Wide)
            .item(
                MenuItem::new(
                    "agent-config-back",
                    sand::Icon::ChevronLeft,
                    t(cx, k::config::MODEL),
                )
                .on_click(move |_, _, cx| {
                    panel.update(cx, |panel, cx| {
                        panel.config.view = View::Main;
                        cx.notify();
                    })
                }),
            )
            .child(list)
    }
}
