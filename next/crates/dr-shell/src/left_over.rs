//! What the account that signed in on this device before leaves to the next
//! one: the model keys, the external Agents' connections, the Markdown
//! folder (ACC-012). They are the device's, not the account's, so whoever
//! signs in next would go on with them without being asked.
//!
//! Whoever keeps such a thing registers it here ([`register`]): whether it
//! is there, and how it is taken away (as its own row in Settings does).
//! `dr-view-account` knows who signed in before, asks, and until it is
//! answered [`hold`]s them all: no request leaves with a key, no external
//! Agent reads a book, the folder is not written. Keepers follow with
//! [`on_hold`].

use std::rc::Rc;

use futures::{FutureExt as _, future::LocalBoxFuture};
use gpui::{App, Global, SharedString};

use crate::strings::t;

type There = Rc<dyn Fn(&mut App) -> LocalBoxFuture<'static, bool>>;

#[derive(Clone)]
struct Thing {
    name: dr_i18n::Key,
    there: There,
    remove: There,
}

#[derive(Default)]
struct Things(Vec<Thing>);

impl Global for Things {}

struct Held(bool);

impl Global for Held {}

/// `there`: whether this device has it, or that cannot be told. `remove`
/// takes it away and says whether it is gone.
pub fn register(
    cx: &mut App,
    name: dr_i18n::Key,
    there: impl Fn(&mut App) -> LocalBoxFuture<'static, bool> + 'static,
    remove: impl Fn(&mut App) -> LocalBoxFuture<'static, bool> + 'static,
) {
    cx.default_global::<Things>().0.push(Thing {
        name,
        there: Rc::new(there),
        remove: Rc::new(remove),
    });
}

/// Whether they wait for the author's answer: nobody uses them.
pub fn held(cx: &App) -> bool {
    cx.try_global::<Held>().is_some_and(|held| held.0)
}

pub fn hold(on: bool, cx: &mut App) {
    if held(cx) != on {
        cx.set_global(Held(on));
        cx.refresh_windows();
    }
}

/// `follow` runs each time they begin or stop to be held.
pub fn on_hold(cx: &mut App, mut follow: impl FnMut(bool, &mut App) + 'static) {
    cx.observe_global::<Held>(move |cx| follow(held(cx), cx))
        .detach();
}

/// Names what is there.
pub fn there(cx: &mut App) -> LocalBoxFuture<'static, Vec<SharedString>> {
    let things = cx.default_global::<Things>().0.clone();
    let asked: Vec<_> = things
        .into_iter()
        .map(|thing| (t(cx, thing.name), (thing.there)(cx)))
        .collect();
    async move {
        let mut names = Vec::new();
        for (name, there) in asked {
            if there.await {
                names.push(name);
            }
        }
        names
    }
    .boxed_local()
}

/// Takes everything away, one after the other; whether all of it is gone.
pub fn remove_all(cx: &mut App) -> LocalBoxFuture<'static, bool> {
    let things = cx.default_global::<Things>().0.clone();
    let app = cx.to_async();
    async move {
        let mut gone = true;
        for thing in things {
            gone &= app.update(|cx| (thing.remove)(cx)).await;
        }
        gone
    }
    .boxed_local()
}
