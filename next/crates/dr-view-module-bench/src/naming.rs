//! How the Agent knows which module is meant (docs/rust-rewrite/
//! custom-modules.md §8): the module's name waits in the empty composer of
//! the project's conversation, where the author sees it and can take it
//! out. What the author wrote or attached there is never touched, and a
//! name nothing was added to goes when its workbench does.
//!
//! A phone's page offers it as it opens and takes it back as it closes
//! ([`crate::phone`]). On the desktop the workbench is a pill among others:
//! the name is there while the pill is in front and its page shows.

use std::collections::HashMap;

use dr_model::id::CustomModuleId;
use dr_shell::{Workspace, nav::Target};
use gpui::{App, Entity, EntityId, Global, Window};

/// The module named in each window's composer, and the words that name it.
///
/// One for the window, not one in each workbench: of two, the one leaving
/// the front must not take away the name of the one coming to it.
#[derive(Default)]
pub(crate) struct Named(HashMap<EntityId, (CustomModuleId, String)>);

impl Global for Named {}

/// What names a module in the composer; `None` for one without a name.
pub(crate) fn words(name: &str) -> Option<String> {
    let name = name.trim();
    (!name.is_empty()).then(|| format!("「{name}」 "))
}

/// Has the desktop's composer name the module whose workbench shows in
/// `ws`, by the name it has now, or none. Not from inside an update of the
/// workspace.
pub(crate) fn follow(ws: &Entity<Workspace>, window: &mut Window, cx: &mut App) {
    let front = {
        let ws = ws.read(cx);
        match ws.nav.current() {
            Some(Target::Module(id)) if ws.page_panels_shown() => Some(id.clone()),
            _ => None,
        }
    };
    let next = front.and_then(|id| {
        let bench = crate::bench_of(ws, &id, cx)?;
        let words = words(bench.read(cx).name()?)?;
        Some((id, words))
    });
    let window_id = ws.entity_id();
    let last = cx.global::<Named>().0.get(&window_id).cloned();
    if next == last {
        return;
    }
    if let Some((id, _)) = last
        && next.as_ref().is_none_or(|(now, _)| *now != id)
    {
        cx.global_mut::<Named>().0.remove(&window_id);
        ws.update(cx, |ws, cx| ws.take_back_agent_words(cx));
    }
    if let Some((id, words)) = next {
        let named = (id, words.clone());
        cx.global_mut::<Named>().0.insert(window_id, named);
        ws.update(cx, |ws, cx| ws.offer_agent_words(words, window, cx));
    }
}
