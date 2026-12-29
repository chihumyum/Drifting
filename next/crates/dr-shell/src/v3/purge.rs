//! The question before something in Recently Deleted is deleted for good
//! (「永久删除」 on one entry or file, 「清空」 on a Tab's section): what goes
//! and how many, and that it cannot be undone. Cancel is what a return, Esc
//! and a click beside it do; only its own button deletes.
use dr_i18n::keys;
use dr_ui::{
    components::{Button, Dialog},
    form,
    text::wrapped,
    touch,
};
use gpui::{prelude::*, *};
use std::rc::Rc;

use crate::{actions::Dismiss, strings::t};

type Run = Box<dyn FnOnce(&mut Window, &mut App)>;

/// The question, drawn over the workspace (on a phone as a card at the
/// foot).
pub struct PurgeQuestion {
    title: SharedString,
    body: SharedString,
    run: Option<Run>,
    focus: FocusHandle,
}

/// Asks `title` with `body` under it; `run` deletes, once the author says
/// so.
pub fn ask(
    title: impl Into<SharedString>,
    body: impl Into<SharedString>,
    run: impl FnOnce(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let (title, body) = (title.into(), body.into());
    let view = cx.new(|cx| PurgeQuestion {
        title,
        body,
        run: Some(Box::new(run)),
        focus: cx.focus_handle(),
    });
    let focus = view.read(cx).focus.clone();
    window.focus(&focus, cx);
    crate::dialogs::show_in(window.window_handle(), cx, view.into());
}

impl PurgeQuestion {
    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn body(&self) -> &str {
        &self.body
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        let id = cx.entity_id();
        crate::dialogs::hide(cx, id);
    }

    pub fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(run) = self.run.take() {
            run(window, cx);
        }
        self.cancel(cx);
    }
}

impl Render for PurgeQuestion {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (no, yes, veil) = (cx.entity(), cx.entity(), cx.entity());
        let cancel = Button::new("v5-purge-cancel", t(cx, keys::common::CANCEL))
            .on_click(move |_, _, cx| no.update(cx, |q, cx| q.cancel(cx)));
        let purge = Button::new("v5-purge-confirm", t(cx, keys::v5_files::PURGE))
            .danger()
            .on_click(move |_, window, cx| yes.update(cx, |q, cx| q.confirm(window, cx)));
        let body = div()
            .id("v5-purge-body")
            .role(gpui::Role::Label)
            .aria_label(self.body.clone())
            .child(wrapped(self.body.clone()));
        let question = if touch::is_phone(cx) {
            let answers = [cancel, purge].map(|button| button.wide().into_any_element());
            let close: touch::Close = Rc::new(move |_, cx| veil.update(cx, |q, cx| q.cancel(cx)));
            let title = self.title.clone();
            form::question("v5-purge", title, body, answers, close, window, cx)
        } else {
            Dialog::new("v5-purge", self.title.clone())
                .body(body)
                .action(cancel)
                .action(purge)
                .on_close(move |_, cx| veil.update(cx, |q, cx| q.cancel(cx)))
                .into_any_element()
        };
        div()
            .track_focus(&self.focus)
            .key_context("PurgeQuestion")
            .on_action(cx.listener(|q, _: &Dismiss, _, cx| q.cancel(cx)))
            .on_key_down(cx.listener(|q, e: &KeyDownEvent, _, cx| {
                if e.keystroke.key == "enter" {
                    cx.stop_propagation();
                    q.cancel(cx);
                }
            }))
            .child(question)
    }
}
