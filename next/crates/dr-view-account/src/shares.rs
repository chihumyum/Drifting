//! 「已分享的链接」 (SFP-035): what 0.1 shared as web pages, which this
//! client lists and stops, from Settings › Account while the service says
//! that there is any. Nothing is shared, updated or commented on here.

use std::collections::HashMap;
use std::rc::Rc;

use dr_account::{AccountErrorCode, Share};
use dr_i18n::keys;
use dr_shell::{
    Services,
    actions::Dismiss,
    strings::{t, tf},
};
use dr_ui::{
    Theme,
    components::{Button, Dialog},
    fonts::Role,
    style::DrStyled,
    touch,
};
use dr_workspace::{
    Actor,
    commands::book::{BookList, ListBooksIn},
};
use gpui::{
    AnyElement, App, AppContext as _, Context, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement as _, Styled, Task, Window,
    div, prelude::FluentBuilder as _, px,
};

use crate::Service;

/// The list scrolls beyond it.
const LIST_HEIGHT: f32 = 360.0;

/// Told what is still shared, after each link that was stopped.
type Left = Rc<dyn Fn(Vec<Share>, &mut App)>;

pub struct SharesDialog {
    shares: Vec<Share>,
    /// The projects of this library, by id.
    projects: HashMap<String, String>,
    /// The link 「停止分享」 was pressed on: asked about before it goes.
    stopping: Option<Share>,
    error: Option<SharedString>,
    left: Left,
    focus: FocusHandle,
    drawn: bool,
    task: Option<Task<()>>,
}

/// The list over the settings; `left` hears what is still shared.
pub(crate) fn open(
    shares: Vec<Share>,
    left: impl Fn(Vec<Share>, &mut App) + 'static,
    window: &Window,
    cx: &mut App,
) {
    let projects = cx
        .try_global::<Services>()
        .and_then(|services| services.library.as_ref())
        .and_then(|lib| {
            lib.run::<BookList>(&Actor::User, ListBooksIn { trashed: true })
                .ok()
        })
        .map(|books| books.output.into_iter().map(|b| (b.id, b.name)).collect())
        .unwrap_or_default();
    let view = cx.new(|cx| SharesDialog {
        shares,
        projects,
        stopping: None,
        error: None,
        left: Rc::new(left),
        focus: cx.focus_handle(),
        drawn: false,
        task: None,
    });
    dr_shell::dialogs::show_in(window.window_handle(), cx, view.into());
}

impl SharesDialog {
    fn busy(&self) -> bool {
        self.task.is_some()
    }

    /// Esc, the mist, the way back: out of the question, or out.
    fn leave(&mut self, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        self.error = None;
        if self.stopping.take().is_none() {
            let id = cx.entity_id();
            cx.defer(move |cx| dr_shell::dialogs::hide(cx, id));
        }
        cx.notify();
    }

    fn ask(&mut self, share: Share, cx: &mut Context<Self>) {
        self.error = None;
        self.stopping = Some(share);
        cx.notify();
    }

    /// 「停止分享」, answered. It leaves the list on the service's word.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.stopping.as_ref().map(|share| share.id.clone()) else {
            return;
        };
        let Some(svc) = cx.try_global::<Service>().map(|s| s.inner.clone()) else {
            return;
        };
        if self.busy() {
            return;
        }
        self.error = None;
        let stopping = {
            let id = id.clone();
            cx.background_spawn(async move { svc.stop_share(&id) })
        };
        self.task = Some(cx.spawn(async move |this, cx| {
            let stopped = stopping.await;
            this.update(cx, |d, cx| {
                d.task = None;
                match stopped {
                    Ok(()) => {
                        d.stopping = None;
                        d.shares.retain(|share| share.id != id);
                        (d.left.clone())(d.shares.clone(), cx);
                    }
                    Err(err) => {
                        log::warn!("a shared link was not stopped: {:?}", err.code);
                        let why = match err.code {
                            AccountErrorCode::Unauthorized => keys::share_link::REAUTH,
                            _ => keys::share_link::FAILED,
                        };
                        d.error = Some(t(cx, why));
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// The question before a link goes, and what came of it.
    fn about(&self, theme: &Theme, cx: &App) -> AnyElement {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(dr_ui::text::wrapped(t(cx, keys::shared_links::STOP_ABOUT)))
            .children(self.error.clone().map(|error| {
                div()
                    .id("shares-error")
                    .debug_selector(|| "shares-error".into())
                    .text_color(theme.palette.danger.solid())
                    .child(dr_ui::text::wrapped(error))
            }))
            .into_any_element()
    }

    fn rows(&self, theme: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (p, s) = (theme.palette, theme.scale);
        let origin = cx
            .try_global::<Service>()
            .and_then(|svc| svc.state.origin.clone());
        let elsewhere = t(cx, keys::shared_links::ELSEWHERE);
        self.shares
            .iter()
            .map(|share| {
                let project = self
                    .projects
                    .get(&share.project_id)
                    .map_or_else(|| elsewhere.clone(), |name| name.clone().into());
                let page = origin.as_ref().map(|origin| share.url(origin));
                let (asked, me) = (share.clone(), cx.entity());
                let open = Button::new(
                    SharedString::from(format!("share-open-{}", share.id)),
                    t(cx, keys::share_link::OPEN),
                )
                .small()
                .text()
                .on_click(move |_, _, cx| {
                    if let Some(page) = &page {
                        cx.open_url(page);
                    }
                });
                let stop = Button::new(
                    SharedString::from(format!("share-stop-{}", share.id)),
                    t(cx, keys::share_link::STOP),
                )
                .small()
                .danger()
                .on_click(move |_, _, cx| me.update(cx, |d, cx| d.ask(asked.clone(), cx)));
                let row = format!("share-{}", share.id);
                div()
                    .debug_selector(move || row)
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .font_role(Role::Ui)
                            .child(
                                div()
                                    .truncate()
                                    .type_px(s.body, s.line_body)
                                    .text_color(p.ink(1).solid())
                                    .child(share.title.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .type_px(s.caption, s.line_caption)
                                    .text_color(p.muted().solid())
                                    .child(project),
                            ),
                    )
                    .child(open)
                    .child(stop)
                    .into_any_element()
            })
            .collect()
    }

    fn question(
        &self,
        share: &Share,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = tf(
            cx,
            keys::shared_links::STOP_TITLE,
            &[("title", &share.title)],
        );
        let about = self.about(theme, cx);
        let (no, yes, off) = (cx.entity(), cx.entity(), cx.entity());
        let cancel = Button::new("shares-stop-cancel", t(cx, keys::common::CANCEL))
            .disabled(self.busy())
            .on_click(move |_, _, cx| no.update(cx, |d, cx| d.leave(cx)));
        let stop = Button::new("shares-stop-yes", t(cx, keys::share_link::STOP))
            .danger()
            .disabled(self.busy())
            .busy(self.busy())
            .on_click(move |_, _, cx| yes.update(cx, |d, cx| d.stop(cx)));
        let off = move |_: &mut Window, cx: &mut App| off.update(cx, |d, cx| d.leave(cx));
        if theme.touch() {
            let answers = [cancel, stop].map(|button| button.wide().into_any_element());
            return dr_ui::form::question(
                "shares-stop",
                title,
                about,
                answers,
                Rc::new(off),
                window,
                cx,
            );
        }
        let s = theme.scale;
        Dialog::new("shares-stop", title)
            .width(440.0)
            .body(div().type_px(s.secondary, s.line_body).child(about))
            .on_close(off)
            .action(cancel)
            .action(stop)
            .into_any_element()
    }

    fn list(&self, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let title = t(cx, keys::shared_links::TITLE);
        let rows = self.rows(theme, cx);
        let none = rows.is_empty().then(|| {
            div()
                .font_role(Role::Ui)
                .text_color(theme.palette.muted().solid())
                .child(t(cx, keys::share_link::LIST_EMPTY))
        });
        let off = cx.entity();
        let off = move |_: &mut Window, cx: &mut App| off.update(cx, |d, cx| d.leave(cx));
        let list = div()
            .id("shares-list")
            .debug_selector(|| "shares-list".into())
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .children(none)
            .children(rows)
            .overflow_y_scroll();
        if theme.touch() {
            return touch::Page::new("shares-page", title, t(cx, keys::shell_ui::BACK_PLAIN), off)
                .render(list.flex_1().min_h_0().px(px(20.0)), window, cx)
                .into_any_element();
        }
        Dialog::new("shares", title)
            .width(520.0)
            .body(list.max_h(px(LIST_HEIGHT)))
            .on_close(off)
            .into_any_element()
    }
}

impl Render for SharesDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.drawn {
            self.drawn = true;
            self.focus.focus(window, cx);
        }
        let theme = Theme::of(window, cx);
        let shown = match self.stopping.clone() {
            Some(share) if !theme.touch() => self.question(&share, &theme, window, cx),
            Some(share) => div()
                .child(self.list(&theme, window, cx))
                .child(self.question(&share, &theme, window, cx))
                .into_any_element(),
            None => self.list(&theme, window, cx),
        };
        div()
            .track_focus(&self.focus)
            .on_action(cx.listener(|d, _: &Dismiss, _, cx| d.leave(cx)))
            .when(theme.touch(), |el| el.absolute().inset_0())
            .child(shown)
    }
}

#[cfg(test)]
mod tests;
