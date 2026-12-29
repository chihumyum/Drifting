//! M31: the Agent companion and its library-scoped runtime.

pub mod connection;
pub mod connection_view;
pub mod consent;
pub mod controller;
mod data;
pub mod delete_dialog;
pub mod home_cards;
pub mod hub;
pub mod images;
pub mod local;
pub mod local_view;
pub mod markdown;
pub mod mcp;
pub mod mcp_settings;
pub mod onboarding;
pub mod panel;
pub mod project_memory;
mod prompt;
pub mod references;
mod review_bridge;
pub mod settings;
pub mod skill_settings;
pub mod state;
pub mod tools;
pub mod view_asset;
pub mod working_memory;

use dr_agent::{Driver, ToolExecutor};
use dr_agent_providers::{HttpClient, ProviderDriver, consent::Consents, credentials::Credentials};
use futures::FutureExt as _;
use gpui::{App, AppContext as _, Entity, Global, KeyBinding, WeakEntity};
use std::sync::Arc;

use connection::Connections;
use hub::AgentHub;
use panel::{AgentPanel, PanelHead};

pub struct AgentViews {
    pub connections: Entity<Connections>,
    pub hub: Entity<AgentHub>,
    panels: Vec<WeakEntity<AgentPanel>>,
    _review_bridge: Entity<review_bridge::BridgeWatcher>,
}
impl Global for AgentViews {}

pub fn panels(cx: &App) -> Vec<Entity<AgentPanel>> {
    cx.try_global::<AgentViews>()
        .map(|views| {
            views
                .panels
                .iter()
                .filter_map(WeakEntity::upgrade)
                .collect()
        })
        .unwrap_or_default()
}

/// Production initialization uses F7's complete identity, including the
/// isolated worktree/profile keychain service. No credential reaches settings.
pub fn init(identity: &dr_platform::Identity, cx: &mut App) {
    let http = match HttpClient::new() {
        Ok(http) => http,
        Err(error) => {
            log::error!("Agent HTTP initialization: {error}");
            return;
        }
    };
    let secrets = Arc::new(dr_platform::secrets::SecretStore::for_identity(identity));
    let credentials = Credentials::new(secrets);
    let provider = ProviderDriver::new(http, Consents::new(), credentials);
    // The MCP endpoint lists the catalog these same book tools resolve.
    let tools = cx
        .try_global::<mcp::McpGlobal>()
        .map(|global| tools::CompanionTools::shared(global.tools.clone(), global.slot.clone()))
        .unwrap_or_else(|| tools::CompanionTools::with_plugins(Default::default()));
    init_with(provider.clone(), Arc::new(provider), Arc::new(tools), cx);
    let hub = cx.global::<AgentViews>().hub.clone();
    hub.update(cx, |hub, _| hub.set_titles_enabled(true));
}

/// Injection seam for synthetic desktop acceptance and later runtime tool
/// composition. Every path still goes through one controller and Runtime.
pub fn init_with(
    provider: ProviderDriver,
    driver: Arc<dyn Driver>,
    tools: Arc<dyn ToolExecutor>,
    cx: &mut App,
) {
    init_with_service(
        connection::ConnectionService::new(provider),
        driver,
        tools,
        cx,
    );
}

pub fn init_with_service(
    service: connection::ConnectionService,
    driver: Arc<dyn Driver>,
    tools: Arc<dyn ToolExecutor>,
    cx: &mut App,
) {
    let connections = cx.new(|cx| Connections::with_service(service, cx));
    let hub = cx.new(|_| AgentHub::new(driver, tools));
    let bridge = review_bridge::install(&hub, &connections, cx);
    cx.set_global(AgentViews {
        connections: connections.clone(),
        hub: hub.clone(),
        panels: Vec::new(),
        _review_bridge: bridge,
    });
    let weak = connections.downgrade();
    dr_shell::release::before_release(cx, move |cx| {
        weak.upgrade()
            .map(|connections| {
                connections
                    .update(cx, |connections, cx| connections.prepare_release(cx))
                    .boxed_local()
            })
            .unwrap_or_else(|| async { Ok(()) }.boxed_local())
    });
    let (there, gone) = (connections.downgrade(), connections.downgrade());
    dr_shell::left_over::register(
        cx,
        dr_i18n::keys::left_over::KEYS,
        move |cx| {
            let there = there.upgrade().map(|c| c.read(cx).any_connected());
            async move {
                match there {
                    Some(there) => there.await,
                    None => false,
                }
            }
            .boxed_local()
        },
        move |cx| match gone.upgrade() {
            Some(connections) => connections
                .update(cx, |c, cx| c.disconnect_all(cx))
                .boxed_local(),
            None => async { true }.boxed_local(),
        },
    );
    settings::init_with_hub(connections, Some(hub.clone()), cx);
    skill_settings::init(cx);
    hub::install(&hub, cx);
    mcp::attach_agent(&hub, cx);
    dr_shell::keymap::add_bindings(cx, || {
        vec![KeyBinding::new(
            "enter",
            dr_ui::input::field::Submit,
            Some("DrAgentComposer > DrTextArea"),
        )]
    });
    dr_shell::pages::set_companion(cx, |ws, window, cx| {
        let views = cx.global::<AgentViews>();
        let (hub, connections) = (views.hub.clone(), views.connections.clone());
        let body = cx.new(|cx| AgentPanel::new(ws, hub, connections, window, cx));
        let head = cx.new(|cx| PanelHead::new_observed(body.clone(), cx));
        let views = cx.global_mut::<AgentViews>();
        views.panels.retain(|panel| panel.upgrade().is_some());
        if !views
            .panels
            .iter()
            .any(|p| p.entity_id() == body.entity_id())
        {
            views.panels.push(body.downgrade());
        }
        dr_shell::pages::LeftPanel {
            head: head.into(),
            body: body.into(),
        }
    });
    // CW: images a page hands to the Agent (the module workbench's paper)
    // wait in that window's panel's composer.
    dr_shell::pages::set_agent_images(cx, |body, images, cx| {
        if let Ok(panel) = body.clone().downcast::<AgentPanel>() {
            panel.update(cx, |panel, cx| panel.take_images(images, cx));
        }
    });
    // The module a phone's workbench shows, named in the composer under it.
    dr_shell::pages::set_agent_offer(cx, |body, words, cx| {
        if let Ok(panel) = body.clone().downcast::<AgentPanel>() {
            panel.update(cx, |panel, cx| panel.offer_words(words, cx));
        }
    });
    // Words a phone's page hands over (a selection, a name) wait there too.
    dr_shell::pages::set_agent_words(cx, |body, words, cx| {
        if let Ok(panel) = body.clone().downcast::<AgentPanel>() {
            panel.update(cx, |panel, cx| panel.take_words(words, cx));
        }
    });
    // Esc takes the sheet beside the filled panel's conversation first; a
    // library being replaced takes it too.
    dr_shell::pages::set_companion_close_panel(cx, |body, cx| {
        body.clone()
            .downcast::<AgentPanel>()
            .is_ok_and(|panel| panel.update(cx, |panel, cx| panel.close_dock(cx)))
    });
    // Once the workspace that asked is let go of: closing reads it.
    dr_shell::release::before_release(cx, |cx| {
        let app = cx.to_async();
        async move {
            app.update(|cx| {
                for panel in panels(cx) {
                    panel.update(cx, |panel, cx| {
                        panel.close_dock(cx);
                    });
                }
            });
            Ok(())
        }
        .boxed_local()
    });
    // Agent Fill mode ("Agent Rewind"): notify panel when the right pane fills.
    dr_shell::pages::set_companion_fill_width(cx, |body, width, cx| {
        if let Ok(panel) = body.clone().downcast::<AgentPanel>() {
            panel.update(cx, |panel, cx| panel.set_fill_width(width, cx));
        }
    });
}
