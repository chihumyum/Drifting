//! 「删除这条对话？」, from the panel's history and from Settings (AGT-038):
//! it cannot be taken back, and signed in it goes on the account's other
//! devices and in the cloud too (`dr_agent::images::forget_conversation`).

use dr_i18n::keys;
use dr_shell::{actions::Dismiss, strings::t};
use dr_ui::{
    Theme,
    components::{Button, Dialog},
    style::DrStyled,
};
use gpui::{
    App, AppContext as _, Context, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement, Render, SharedString, Window, div,
};
use std::rc::Rc;

type Then = Box<dyn FnOnce(&mut App)>;

/// What else goes with it, for whoever is signed in.
pub(crate) fn elsewhere(cx: &App) -> Option<SharedString> {
    dr_shell::account::is_signed_in(cx).then(|| t(cx, keys::conversation_delete::ELSEWHERE))
}

/// What the question says.
pub fn about(cx: &App) -> SharedString {
    elsewhere(cx).unwrap_or_else(|| t(cx, keys::conversation_delete::HERE))
}

/// Asks in `window`, and runs `then` once the author said so.
pub(crate) fn ask(window: &Window, cx: &mut App, then: impl FnOnce(&mut App) + 'static) {
    let view = cx.new(|cx| DeleteDialog {
        then: Some(Box::new(then)),
        focus: cx.focus_handle(),
        before: None,
        drawn: false,
    });
    dr_shell::dialogs::show_in(window.window_handle(), cx, view.into());
}

struct DeleteDialog {
    then: Option<Then>,
    focus: FocusHandle,
    /// What had the keyboard, which gets it back.
    before: Option<FocusHandle>,
    drawn: bool,
}

impl DeleteDialog {
    fn leave(&mut self, cx: &mut Context<Self>) {
        let (id, before) = (cx.entity_id(), self.before.take());
        dr_shell::dialogs::hide_to(cx, id, before);
    }

    fn delete(&mut self, cx: &mut Context<Self>) {
        self.leave(cx);
        if let Some(then) = self.then.take() {
            cx.defer(then);
        }
    }
}

impl Render for DeleteDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.drawn {
            self.drawn = true;
            self.before = window.focused(cx);
            self.focus.focus(window, cx);
        }
        let theme = Theme::of(window, cx);
        let s = theme.scale;
        let title = t(cx, keys::conversation_delete::TITLE);
        let about = div()
            .debug_selector(|| "agent-delete-about".into())
            .child(dr_ui::text::wrapped(about(cx)));
        let (yes, no, off) = (cx.entity(), cx.entity(), cx.entity());
        let cancel = Button::new("agent-delete-cancel", t(cx, keys::common::CANCEL))
            .on_click(move |_, _, cx| no.update(cx, |d, cx| d.leave(cx)));
        let delete = Button::new("agent-delete-yes", t(cx, keys::common::DELETE))
            .danger()
            .on_click(move |_, _, cx| yes.update(cx, |d, cx| d.delete(cx)));
        let off = move |_: &mut Window, cx: &mut App| off.update(cx, |d, cx| d.leave(cx));
        let shown = if theme.touch() {
            let answers = [cancel, delete].map(|button| button.wide().into_any_element());
            dr_ui::form::question(
                "agent-delete",
                title,
                about,
                answers,
                Rc::new(off),
                window,
                cx,
            )
        } else {
            Dialog::new("agent-delete", title)
                .body(div().type_px(s.secondary, s.line_body).child(about))
                .on_close(off)
                .action(cancel)
                .action(delete)
                .into_any_element()
        };
        div()
            .track_focus(&self.focus)
            .on_action(cx.listener(|d, _: &Dismiss, _, cx| d.leave(cx)))
            .child(shown)
    }
}
