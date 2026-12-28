//! A short notice floating at the bottom of the window (dr-ui's
//! `NotificationPill`): 「已复制位置链接」 after the slash menu's 位置链接.
//! It floats in, stays [`SHOWN`] (a failure [`OFFERED`]), fades and goes; a
//! new one replaces it.
//!
//! A notice can offer to undo one step of the author's (author 2026-11-13):
//! after turning a 层级 off, moving an entry or changing its template, it
//! says what was done and carries 「撤销」; once undone, it says what was
//! undone and carries 「重做」 ([`super::undo`]). Such a notice stays
//! [`OFFERED`], goes when a newer step of the author's in that book makes
//! the offer stale, and is not shown over another book or All Projects.

use std::time::Duration;

use dr_i18n::keys;
use dr_ui::{
    components::{Button, NotificationPill},
    sand::Icon,
};
use gpui::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement, SharedString,
    Styled, deferred, div, px,
};
use serde_json::Value;

use super::Workspace;
use crate::pages::PageViewHost;

/// How long a notice stays before it fades.
pub const SHOWN: Duration = Duration::from_millis(1600);
/// How long a notice offering 「撤销」 or 「重做」, or saying what failed, stays
/// before it fades.
pub const OFFERED: Duration = Duration::from_secs(6);
/// How long its fade takes before it is gone.
const FADE: Duration = Duration::from_millis(400);
/// Above the bottom of the window; on a phone, above the foot row, and its
/// room at the window's sides.
const BOTTOM: f32 = 28.0;
const PHONE_GAP: f32 = 8.0;
/// What All Projects' own buttons take of a phone's foot, over the system's
/// room there (`dr-view-shelf`'s `phone.rs`).
const SHELF_FOOT: f32 = 48.0;

/// The notice on screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Toast {
    pub text: SharedString,
    /// False while it fades.
    pub shown: bool,
    pub icon: Icon,
    /// The step its button undoes or redoes, if it has one.
    pub offer: Option<Offer>,
    /// Its button opens a phone's papers again (「全部关闭」).
    pub papers: bool,
    /// Its button quits without what could not be stored.
    pub quit: bool,
    serial: u64,
}

/// What a notice's button does when it undoes no step.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Press {
    Papers,
    Quit,
    /// Nothing to press; the notice is long and stays as long as one is.
    None,
}

/// What a notice's 「撤销」 / 「重做」 acts on: one journal row of the author's
/// in one book ([`dr_workspace::Workspace::undo_in`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub book: String,
    pub seq: i64,
    /// 「重做」: the step was undone.
    pub redo: bool,
}

impl Workspace {
    /// Shows `text` at the bottom of the window for a moment.
    pub fn toast(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.notice(text.into(), None, cx);
    }

    /// Shows a failure at the bottom of the window.
    pub fn toast_error(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.show_toast(text.into(), Icon::StatusWarning, None, None, cx);
    }

    /// Says that the app is quitting, until it has gone or says why not.
    pub(crate) fn toast_quitting(&mut self, text: SharedString, cx: &mut Context<Self>) {
        self.show_toast(text, Icon::Loader, None, None, cx);
        self.toast_timer = None;
    }

    /// Says what kept the app from quitting; what is typed and cannot be
    /// stored (`held`), with a button to go without it
    /// ([`crate::quit::give_up`]).
    pub(crate) fn toast_not_quit(
        &mut self,
        text: SharedString,
        held: bool,
        cx: &mut Context<Self>,
    ) {
        let press = Some(if held { Press::Quit } else { Press::None });
        self.show_toast(text, Icon::StatusWarning, None, press, cx);
    }

    /// Shows `text` with 「撤销」 for the papers just closed
    /// ([`Workspace::reopen_papers`]).
    pub(super) fn offer_papers(&mut self, text: SharedString, cx: &mut Context<Self>) {
        self.show_toast(text, Icon::Check, None, Some(Press::Papers), cx);
    }

    /// Shows `text` with 「撤销」 for the author's step that journal row
    /// `seq` of `book` recorded (what the command returned as `journal`).
    pub fn offer_undo(
        &mut self,
        text: impl Into<SharedString>,
        book: &str,
        seq: i64,
        cx: &mut Context<Self>,
    ) {
        let offer = Offer {
            book: book.to_owned(),
            seq,
            redo: false,
        };
        self.notice(text.into(), Some(offer), cx);
    }

    pub(super) fn notice(
        &mut self,
        text: SharedString,
        offer: Option<Offer>,
        cx: &mut Context<Self>,
    ) {
        self.show_toast(text, Icon::Check, offer, None, cx);
    }

    fn show_toast(
        &mut self,
        text: SharedString,
        icon: Icon,
        offer: Option<Offer>,
        press: Option<Press>,
        cx: &mut Context<Self>,
    ) {
        let (papers, quit) = (press == Some(Press::Papers), press == Some(Press::Quit));
        // The same notice again (every key while the disk is full) stays as it
        // is, only longer: a new one would fade in from the start each time.
        let again = self.toast.as_ref().filter(|t| {
            t.shown
                && t.text == text
                && t.icon == icon
                && t.offer == offer
                && t.papers == papers
                && t.quit == quit
        });
        let serial = match again {
            Some(shown) => shown.serial,
            None => self.toast.as_ref().map_or(0, |t| t.serial) + 1,
        };
        // A failure is read to its end; often it says what to do about it.
        let stays = if offer.is_some() || press.is_some() || icon == Icon::StatusWarning {
            OFFERED
        } else {
            SHOWN
        };
        self.toast = Some(Toast {
            text,
            shown: true,
            icon,
            offer,
            papers,
            quit,
            serial,
        });
        self.toast_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(stays).await;
            let fading = this.update(cx, |ws, cx| match ws.toast.as_mut() {
                Some(t) if t.serial == serial => {
                    t.shown = false;
                    cx.notify();
                    true
                }
                _ => false,
            });
            if !matches!(fading, Ok(true)) {
                return;
            }
            cx.background_executor().timer(FADE).await;
            this.update(cx, |ws, cx| {
                if ws.toast.as_ref().is_some_and(|t| t.serial == serial) {
                    ws.toast = None;
                    cx.notify();
                }
            })
            .ok();
        }));
        cx.notify();
    }

    /// Takes the notice away now when it offers a step the author can no
    /// longer take that way: journal row `newer` of the author's came after
    /// it, in `book` (`None`: in no book or another one).
    pub(super) fn drop_stale_offer(
        &mut self,
        newer: i64,
        book: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let stale = self
            .toast
            .as_ref()
            .and_then(|t| t.offer.as_ref())
            .is_some_and(|o| {
                // A new step anywhere ends every redo; an undo, only a new
                // step in its own book.
                o.seq < newer && (o.redo || book == Some(o.book.as_str()))
            });
        if stale {
            self.toast = None;
            self.toast_timer = None;
            cx.notify();
        }
    }

    /// The notice's 「撤销」 for the papers it says were closed.
    pub fn press_toast_papers(&mut self, cx: &mut Context<Self>) {
        if self.toast.take_if(|toast| toast.papers).is_some() {
            self.toast_timer = None;
            self.reopen_papers(cx);
        }
    }

    /// The notice's 「不存，直接退出」.
    pub fn press_toast_quit(&mut self, cx: &mut Context<Self>) {
        if self.toast.take_if(|toast| toast.quit).is_some() {
            self.toast_timer = None;
            cx.notify();
            cx.defer(crate::quit::give_up);
        }
    }

    /// The offer of the notice on screen, while its book is the open one.
    fn live_offer(&self) -> Option<&Offer> {
        let offer = self.toast.as_ref()?.offer.as_ref()?;
        (!self.shelf_open && offer.book == self.book_id).then_some(offer)
    }

    /// The notice's 「撤销」 / 「重做」, as pressing it does: nothing when the
    /// notice offers nothing for the open book.
    pub fn press_toast_offer(&mut self, cx: &mut Context<Self>) {
        let Some(offer) = self.live_offer().cloned() else {
            return;
        };
        let text = self.toast.as_ref().map(|t| t.text.clone());
        self.toast = None;
        self.toast_timer = None;
        cx.notify();
        self.undo_in_book(offer.redo, Some(offer.seq), text, cx);
    }

    /// The notice over everything, centred at the bottom. A phone's card
    /// comes up over the same place and goes before it: ⋯ has the step the
    /// notice offers.
    pub(super) fn toast_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let toast = self.toast.as_ref().filter(|toast| {
            let of_this_book = toast.offer.is_none() || self.live_offer().is_some();
            let of_this_book = of_this_book && !(toast.papers && self.shelf_open);
            of_this_book && !self.phone.card_up()
        })?;
        let mut pill = NotificationPill::new(
            gpui::ElementId::Name(format!("workspace-toast-{}", toast.serial).into()),
            toast.text.clone(),
        )
        .icon(toast.icon)
        .shown(toast.shown);
        if toast.icon == Icon::StatusWarning {
            pill = pill.danger();
        }
        let undo = keys::mobile_workspace::editor_accessory::UNDO;
        let button = |label| {
            Button::new(
                gpui::ElementId::Name(format!("workspace-toast-offer-{}", toast.serial).into()),
                crate::t(cx, label),
            )
        };
        if let Some(offer) = self.live_offer() {
            let label = if offer.redo {
                keys::mobile_workspace::editor_accessory::REDO
            } else {
                undo
            };
            let press = cx.listener(|ws, _, _, cx| ws.press_toast_offer(cx));
            pill = pill.action(button(label).on_click(press));
        } else if toast.papers {
            let press = cx.listener(|ws, _, _, cx| ws.press_toast_papers(cx));
            pill = pill.action(button(undo).on_click(press));
        } else if toast.quit {
            let press = cx.listener(|ws, _, _, cx| ws.press_toast_quit(cx));
            pill = pill.action(button(keys::shell_ui::QUIT_UNSAVED).on_click(press));
        }
        let (bottom, sides) = if dr_ui::touch::is_phone(cx) {
            let foot = dr_ui::touch::foot(cx);
            let foot = if self.shelf_open {
                foot + SHELF_FOOT
            } else {
                self.phone.keys_top.unwrap_or(foot)
            };
            (foot + PHONE_GAP, PHONE_GAP)
        } else {
            (BOTTOM, 0.0)
        };
        Some(
            deferred(
                div()
                    .debug_selector(|| "workspace-toast".into())
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom(px(bottom))
                    .px(px(sides))
                    .flex()
                    .justify_center()
                    .child(pill),
            )
            .with_priority(300)
            .into_any_element(),
        )
    }
}

/// `label · name` for a notice, or the label alone without a name.
pub fn offer_text(label: SharedString, name: &str) -> SharedString {
    let name = name.trim();
    if name.is_empty() {
        label
    } else {
        format!("{label} · {name}").into()
    }
}

/// After a write of the author's from a page of `host`'s book: offers to
/// undo it ([`Workspace::offer_undo`]), saying `label` and the entry's
/// title. `answer` is what the command returned (its `journal` row);
/// nothing shows without one, or once the window shows another book.
pub fn offer_undo_after(
    host: &PageViewHost,
    label: SharedString,
    entry: &str,
    answer: &Value,
    cx: &mut App,
) {
    let Some(seq) = answer["journal"].as_i64() else {
        return;
    };
    let Some(ws) = host.workspace.upgrade() else {
        return;
    };
    let name = host
        .book
        .v3()
        .and_then(|v| v.entry(entry))
        .map(|e| e.title.clone())
        .unwrap_or_default();
    let text = offer_text(label, &name);
    let book = host.book_id.clone();
    let library = host.library.clone();
    ws.update(cx, |ws, cx| {
        let same = ws.book_id == book
            && ws
                .library
                .as_ref()
                .is_some_and(|lib| std::ptr::eq(lib.library(), library.library()));
        if same {
            ws.offer_undo(text, &book, seq, cx);
        }
    });
}
