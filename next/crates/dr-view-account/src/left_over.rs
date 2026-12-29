//! Another account signs in on this device while the model keys, the
//! external Agents' connections or the Markdown folder of the one before
//! are still here (ACC-012): whoever signed in is asked, once, whether to go
//! on with them or to take them all away. Until the answer they are held
//! ([`dr_shell::left_over`]).
//!
//! Which account they are for is the device's own memory ([`OWNER_KEY`]),
//! written when an account opens its library with nothing of another's here,
//! and by the answer. Closing the app is no answer: the next start asks
//! again. Signed out, nothing is asked and nothing is held.

use dr_account::AccountState;
use dr_i18n::keys;
use dr_shell::{Settings, Workspace, left_over, t};
use dr_ui::{
    Theme,
    components::{Button, Dialog},
    fonts::Role,
    style::DrStyled,
};
use gpui::{
    AnyElement, App, AppContext as _, Context, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement, Render, SharedString, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use std::rc::Rc;

use crate::Service;

/// Device memory: the account id the things above are for.
pub const OWNER_KEY: &str = "account.device_owner";

/// Whom to ask, and about what.
#[derive(Default)]
struct Asking {
    account: Option<String>,
    things: Vec<SharedString>,
}

impl gpui::Global for Asking {}

pub(crate) fn init(cx: &mut App) {
    let state = cx.global::<Service>().state.clone();
    account_changed(&state, cx);
    // One dialog at a time is over a window: the question comes up when the
    // one that was there (the sign-in's) is gone.
    cx.observe_new::<Workspace>(|_, window, cx| {
        if window.is_some() {
            cx.observe_self(|_, cx| cx.defer(show)).detach();
        }
    })
    .detach();
    dr_shell::release::after_release(cx, |cx| cx.defer(show));
}

/// Before the library of `state` opens.
pub(crate) fn account_changed(state: &AccountState, cx: &mut App) {
    if !cx.has_global::<Settings>() {
        return;
    }
    let account = state.is_account_library.then(|| match &state.user {
        Some(user) => Some(user.id.clone()),
        None => cx.global::<Service>().inner.library_account(),
    });
    let Some(account) = account.flatten() else {
        cx.set_global(Asking::default());
        left_over::hold(false, cx);
        return;
    };
    let owner = Settings::device_memory(cx, OWNER_KEY);
    match owner.as_ref().and_then(|owner| owner.as_str()) {
        Some(owner) if owner != account => {}
        _ => return settle(&account, cx),
    }
    if cx.default_global::<Asking>().account.as_ref() == Some(&account) {
        return;
    }
    left_over::hold(true, cx);
    cx.set_global(Asking {
        account: Some(account.clone()),
        things: Vec::new(),
    });
    look(account, cx);
}

/// They are for `account` from now on.
fn settle(account: &str, cx: &mut App) {
    if Settings::device_memory(cx, OWNER_KEY)
        .as_ref()
        .and_then(|v| v.as_str())
        != Some(account)
    {
        Settings::set_device_memory(cx, OWNER_KEY, Some(account.into()));
    }
    cx.set_global(Asking::default());
    left_over::hold(false, cx);
}

/// Whether `account` is still the one to ask.
fn is_asked(account: &str, cx: &App) -> bool {
    cx.try_global::<Asking>()
        .is_some_and(|asking| asking.account.as_deref() == Some(account))
}

fn look(account: String, cx: &mut App) {
    cx.spawn(async move |cx| {
        let things = cx.update(left_over::there).await;
        cx.update(|cx| {
            if !is_asked(&account, cx) {
                return;
            }
            if things.is_empty() {
                return settle(&account, cx);
            }
            cx.global_mut::<Asking>().things = things;
            show(cx);
        });
    })
    .detach();
}

/// Puts the question over the window, unless something else is there.
fn show(cx: &mut App) {
    let Some(asking) = cx.try_global::<Asking>() else {
        return;
    };
    let Some(account) = asking.account.clone().filter(|_| !asking.things.is_empty()) else {
        return;
    };
    if dr_shell::release::is_releasing(cx) {
        return;
    }
    let things = asking.things.clone();
    dr_shell::workspace::with_workspace(cx, move |ws, _, cx| {
        if !ws.modal() && is_asked(&account, cx) {
            let view = cx.new(|cx| LeftOverDialog {
                account,
                things,
                removing: None,
                failed: false,
                focus: cx.focus_handle(),
                before: None,
                drawn: false,
            });
            ws.dialog = Some(view.into());
            cx.notify();
        }
    });
}

pub struct LeftOverDialog {
    account: String,
    things: Vec<SharedString>,
    removing: Option<gpui::Task<()>>,
    /// Something could not be taken away.
    failed: bool,
    focus: FocusHandle,
    before: Option<FocusHandle>,
    drawn: bool,
}

impl LeftOverDialog {
    fn done(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        settle(&self.account, cx);
        let (id, before) = (cx.entity_id(), self.before.take());
        dr_shell::dialogs::hide_to(cx, id, before);
        window.refresh();
    }

    /// 「继续使用」: they are this account's from now on.
    pub fn keep(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.removing.is_none() {
            self.done(window, cx);
        }
    }

    /// 「全部移除」: what is left after it is asked about again.
    pub fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.removing.is_some() {
            return;
        }
        self.failed = false;
        self.removing = Some(cx.spawn_in(window, async move |this, cx| {
            let Ok(removing) = cx.update(|_, cx| left_over::remove_all(cx)) else {
                return;
            };
            let gone = removing.await;
            let Ok(left) = cx.update(|_, cx| left_over::there(cx)) else {
                return;
            };
            let left = left.await;
            this.update_in(cx, |d, window, cx| {
                d.removing = None;
                if gone && left.is_empty() {
                    return d.done(window, cx);
                }
                d.failed = true;
                if !left.is_empty() {
                    d.things = left;
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn about(&self, theme: &Theme, cx: &App) -> AnyElement {
        div()
            .id("left-over-about")
            .debug_selector(|| "left-over-about".into())
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .font_role(Role::Ui)
            .text_color(theme.palette.ink(2).solid())
            .children(
                self.things
                    .iter()
                    .map(|thing| div().w_full().child(dr_ui::text::wrapped(thing.clone()))),
            )
            .when(self.failed, |about| {
                about.child(dr_ui::text::wrapped(t(cx, keys::left_over::FAILED)))
            })
            .into_any_element()
    }
}

impl Render for LeftOverDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.drawn {
            self.drawn = true;
            self.before = window.focused(cx);
            self.focus.focus(window, cx);
        }
        let theme = Theme::of(window, cx);
        let s = theme.scale;
        let title = t(cx, keys::left_over::TITLE);
        let about = self.about(&theme, cx);
        let busy = self.removing.is_some();
        let (keep, remove) = (cx.entity(), cx.entity());
        let keep = Button::new("left-over-keep", t(cx, keys::left_over::KEEP))
            .primary()
            .disabled(busy)
            .on_click(move |_, window, cx| keep.update(cx, |d, cx| d.keep(window, cx)));
        let remove = Button::new("left-over-remove", t(cx, keys::left_over::REMOVE))
            .disabled(busy)
            .busy(busy)
            .on_click(move |_, window, cx| remove.update(cx, |d, cx| d.remove(window, cx)));
        let shown = if theme.touch() {
            let answers = [remove, keep].map(|button| button.wide().into_any_element());
            // A press off the card answers nothing.
            let off: dr_shell::dialogs::Close = Rc::new(|_, _| {});
            dr_ui::form::question("left-over", title, about, answers, off, window, cx)
        } else {
            Dialog::new("left-over", title)
                .width(440.0)
                .body(div().type_px(s.secondary, s.line_body).child(about))
                .action(remove)
                .action(keep)
                .into_any_element()
        };
        div().track_focus(&self.focus).child(shown)
    }
}

#[cfg(test)]
mod tests;
