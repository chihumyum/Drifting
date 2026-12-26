//! The system's own menu over text, on a phone (docs/rust-rewrite/phone.md):
//! 粘贴 and 全选 where the caret stands, 拷贝 and the like over selected
//! words. The system words and places it, and what it pastes needs no asking
//! (an app that reads another's copy by itself makes iOS ask the author).
//!
//! GPUI has none, so the app puts its own in at start ([`set_system`]). Where
//! there is none (a desktop, a phone's layout on a desktop) nothing here
//! shows, and the row over the keyboard keeps its 拷贝.

use std::rc::Rc;

use gpui::{App, Bounds, Global, Pixels, SharedString, Window};

/// What every text field on the system has, in the system's own words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    Cut,
    Copy,
    Paste,
    SelectAll,
}

/// One of the menu's items.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Edit(Edit),
    /// Drifting's own, in Drifting's words.
    Own(SharedString),
}

/// Told which of [`Menu::items`] was taken.
pub type Take = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(Clone)]
pub struct Menu {
    pub items: Vec<Item>,
    /// The words or the caret it is for, in the window: it stands clear of
    /// them.
    pub over: Bounds<Pixels>,
    pub take: Take,
}

/// The system's menu.
pub trait System {
    /// Shows `menu`, in place of the one before. One with nothing to do now
    /// (粘贴 with nothing copied) is left out.
    fn show(&self, menu: Menu, window: &mut Window, cx: &mut App);

    fn hide(&self, cx: &mut App);

    /// Whether it is up, or was put away by the touch that is being handled:
    /// that touch was for the menu, and does not bring it back.
    fn up(&self) -> bool;

    /// A finger came down on the app, before anything else in it hears of
    /// that. For a system that leaves it to the app to put the menu away.
    fn touched(&self, _cx: &mut App) {}
}

struct Installed(Rc<dyn System>);

impl Global for Installed {}

/// Text shows its menu through `system` from now on.
pub fn set_system(system: Rc<dyn System>, cx: &mut App) {
    cx.set_global(Installed(system));
}

fn system(cx: &App) -> Option<Rc<dyn System>> {
    cx.try_global::<Installed>().map(|it| it.0.clone())
}

/// Whether the system has a menu for text here.
pub fn has(cx: &App) -> bool {
    cx.has_global::<Installed>()
}

/// [`System::up`].
pub fn up(cx: &App) -> bool {
    system(cx).is_some_and(|it| it.up())
}

pub fn show(menu: Menu, window: &mut Window, cx: &mut App) {
    if let Some(system) = system(cx) {
        system.show(menu, window, cx);
    }
}

pub fn hide(cx: &mut App) {
    if let Some(system) = system(cx) {
        system.hide(cx);
    }
}

/// [`System::touched`].
pub(crate) fn touched(cx: &mut App) {
    if let Some(system) = system(cx) {
        system.touched(cx);
    }
}
