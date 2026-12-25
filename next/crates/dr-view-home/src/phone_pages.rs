//! The pages Project Home's 「项目模板」 line opens on a phone
//! (`docs/rust-rewrite/phone.md`): 项目模板 itself (where the project came
//! from, 成书, the two goals, 主动建议; 结构, 写给 Agent; 另存为项目模板),
//! and over it 写给 Agent and 另存为项目模板.
//!
//! One dialog of the shell's holds them all, drawn one over the other. The
//! fields, what they store and when are Home's own ([`crate::Field`]):
//! leaving a field stores it, as on the desktop; 「取消」 puts back what was
//! stored.

use std::rc::Rc;

use dr_i18n::{keys, number::grouped};
use dr_shell::{Settings, settings::registry, t};
use dr_ui::{
    Theme,
    components::{Button, Switch, scroll_y},
    fonts::Role,
    input::field::{FieldEvent, TextField},
    sand::{self, Icon},
    style::DrStyled,
    touch,
};
use gpui::{
    AnyElement, App, Context, Div, Entity, Focusable as _, IntoElement, ParentElement, Render,
    SharedString, Stateful, Styled, Subscription, WeakEntity, Window, div, prelude::*, px,
};

use crate::{
    Field, SaveProjectTemplateHost,
    phone::{ROW, buttons, card, rule, slip},
    save_template::SaveTemplateDialog,
    v3::Home,
};

/// A page's side margins and what it leaves over the window's foot.
const SIDE: f32 = 16.0;
const FOOT: f32 = 44.0;

/// What is open over 项目模板.
enum Over {
    /// 写给 Agent.
    Agent,
    /// 另存为项目模板.
    Save(Entity<SaveTemplateDialog>),
}

pub struct HomePages {
    home: WeakEntity<Home>,
    over: Option<Over>,
    /// The goal being typed, in a card at the foot.
    goal: Option<Field>,
    _live: Vec<Subscription>,
}

/// Opens 项目模板 over the window.
pub(crate) fn open(home: WeakEntity<Home>, window: &mut Window, cx: &mut App) {
    let Some(home) = home.upgrade() else {
        return;
    };
    if dr_shell::release::is_releasing(cx) {
        return;
    }
    let handle = window.window_handle();
    let view = cx.new(|cx| HomePages::new(&home, window, cx));
    dr_shell::dialogs::show_in(handle, cx, view.into());
}

impl HomePages {
    fn new(home: &Entity<Home>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (words, daily) = {
            let inline = &home.read(cx).inline;
            (inline.word_target.clone(), inline.daily_word_target.clone())
        };
        let unit = t(cx, keys::common::WORDS);
        let mut live = vec![
            cx.observe(home, |_, _, cx| cx.notify()),
            // The library was let go of, or another book opened: Home and
            // its fields are gone.
            cx.observe_release(home, |_, _, cx| {
                let id = cx.entity_id();
                dr_shell::dialogs::hide(cx, id);
            }),
            cx.observe_global::<dr_shell::Strings>(|_, cx| cx.notify()),
            cx.observe_global::<Settings>(|_, cx| cx.notify()),
        ];
        for field in [&words, &daily] {
            field.update(cx, |f, cx| f.set_meta(Some(unit.clone()), cx));
            live.push(
                cx.subscribe_in(field, window, |pages, _, event: &FieldEvent, _, cx| {
                    // Home stored it, or put it back.
                    if matches!(event, FieldEvent::Submitted(_) | FieldEvent::Cancelled) {
                        pages.goal = None;
                        cx.notify();
                    }
                }),
            );
        }
        Self {
            home: home.downgrade(),
            over: None,
            goal: None,
            _live: live,
        }
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // What is being typed is left, so stored.
        window.blur(cx);
        let id = cx.entity_id();
        dr_shell::dialogs::hide(cx, id);
    }

    /// Back to 项目模板 from what is over it.
    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.blur(cx);
        self.over = None;
        cx.notify();
    }

    fn type_goal(&mut self, field: Field, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.home.upgrade().map(|h| goal_input(&h, field, cx)) else {
            return;
        };
        self.goal = Some(field);
        window.focus(&input.focus_handle(cx), cx);
        input.update(cx, |f, cx| f.select_all_text(cx));
        cx.notify();
    }

    /// Closes the goal's card: `keep` stores what was typed (as leaving the
    /// field does), without it the stored goal is shown again.
    fn leave_goal(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.goal.take() else {
            return;
        };
        if let Some(home) = self.home.upgrade() {
            home.update(cx, |h, cx| {
                if keep {
                    h.save(field, false, cx);
                } else {
                    h.revert(field, 0, cx);
                }
            });
        }
        window.blur(cx);
        cx.notify();
    }

    fn structure(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ws) = self.home.upgrade().and_then(|h| h.read(cx).ws.upgrade()) else {
            return;
        };
        self.close(window, cx);
        // Once this page is gone: the structure takes its place.
        window.defer(cx, move |window, cx| {
            ws.update(cx, |ws, cx| ws.open_template_structure(window, cx));
        });
    }

    fn save_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(home) = self.home.upgrade() else {
            return;
        };
        let (workspace, library, book_id) = {
            let h = home.read(cx);
            let Some(library) = h.lib.as_ref().map(dr_workspace::Workspace::downgrade) else {
                return;
            };
            (h.ws.clone(), library, h.inline.synced_book_id.clone())
        };
        let host = SaveProjectTemplateHost {
            workspace,
            library,
            book_id,
        };
        let pages = cx.weak_entity();
        let close = Rc::new(move |cx: &mut App| {
            pages
                .update(cx, |pages, cx| {
                    pages.over = None;
                    cx.notify();
                })
                .ok();
        });
        if let Some(dialog) = crate::save_template::inside(host, close, window, cx) {
            self.over = Some(Over::Save(dialog));
            cx.notify();
        }
    }

    fn template(
        &self,
        home: &Entity<Home>,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme.palette;
        let locale = Settings::locale(cx);
        let (book, has_book, targets, copy) = {
            let h = home.read(cx);
            (
                h.ws.upgrade().map(|ws| ws.read(cx).book.clone()),
                h.has_book(),
                h.inline.targets_base,
                h.template_workspace(),
            )
        };
        let custom = dr_shell::v3::custom_templates_enabled(cx);
        let entity = cx.entity();

        // Where it came from, and what the project is.
        let mut first: Vec<AnyElement> = Vec::new();
        if !copy
            && let Some((from, author, said)) = book
                .as_ref()
                .and_then(|book| crate::project_template::format_source_parts(book, cx))
        {
            let from = match author {
                Some(author) => format!("{from} · {author}").into(),
                None => from,
            };
            first.push(
                line(
                    "v3-home-template-source",
                    t(cx, keys::project_home::project_template::SOURCE),
                    theme,
                )
                .aria_label(said)
                .child(value(from, theme))
                .into_any_element(),
            );
        }
        let weak = self.home.clone();
        first.push(switch(
            "v3-home-has-book",
            t(cx, keys::project_home::project_template::BOOK),
            has_book,
            theme,
            move |on, _, cx| {
                weak.update(cx, |h, cx| h.set_has_book(on, cx)).ok();
            },
        ));
        first.extend(failed(home, Field::HasBook, window, cx));
        if has_book {
            for (field, id, name, stored) in [
                (
                    Field::DailyTarget,
                    "v3-home-daily-target",
                    keys::project_home::settings::DAILY_GOAL,
                    targets[1],
                ),
                (
                    Field::WordTarget,
                    "v3-home-word-target",
                    keys::project_home::settings::PROJECT_TARGET,
                    targets[0],
                ),
            ] {
                let words = grouped(stored.max(0) as u64, locale);
                let shown =
                    dr_shell::strings::tf(cx, keys::project_home::WORDS, &[("words", &words)]);
                let entity = entity.clone();
                first.push(
                    line(id, t(cx, name), theme)
                        .role(gpui::Role::Button)
                        .on_click(move |_, window, cx| {
                            entity.update(cx, |pages, cx| pages.type_goal(field, window, cx))
                        })
                        .child(value(shown, theme))
                        .child(chevron(theme))
                        .into_any_element(),
                );
                first.extend(failed(home, field, window, cx));
            }
        }
        first.push(switch(
            "v3-home-proactive",
            t(cx, keys::project_home::settings::PROACTIVE),
            Settings::read(cx).bool(registry::AGENT_PROACTIVE),
            theme,
            |on, _, cx| {
                if let Err(err) =
                    Settings::update(cx, |s| s.set(registry::AGENT_PROACTIVE, on.into(), None))
                {
                    log::warn!("agent.proactive_suggestions was not stored: {err:?}");
                }
            },
        ));

        let mut second: Vec<AnyElement> = Vec::new();
        if custom && let Some(v3) = book.as_ref().and_then(|book| book.v3()) {
            let entity = entity.clone();
            second.push(
                line("v3-home-structure", t(cx, keys::v5_fill::STRUCTURE), theme)
                    .role(gpui::Role::Button)
                    .on_click(move |_, window, cx| {
                        entity.update(cx, |pages, cx| pages.structure(window, cx))
                    })
                    .child(value(
                        dr_shell::v3::template_structure::template_meta(v3, cx),
                        theme,
                    ))
                    .child(chevron(theme))
                    .into_any_element(),
            );
        }
        {
            let entity = entity.clone();
            second.push(
                line(
                    "v3-home-for-agent",
                    t(cx, keys::template_editor::FOR_AGENT),
                    theme,
                )
                .role(gpui::Role::Button)
                .on_click(move |_, _, cx| {
                    entity.update(cx, |pages, cx| {
                        pages.over = Some(Over::Agent);
                        cx.notify();
                    })
                })
                .child(chevron(theme))
                .into_any_element(),
            );
        }
        second.extend(failed(home, Field::Agent, window, cx));

        let save = (custom
            && crate::has_save_project_template(cx)
            && home.read(cx).lib.is_some()
            && !copy)
            .then(|| {
                let entity = entity.clone();
                line(
                    "v3-home-save-project-template",
                    t(cx, keys::project_home::project_template::SAVE_AS),
                    theme,
                )
                .role(gpui::Role::Button)
                .text_color(p.accent.solid())
                .on_click(move |_, window, cx| {
                    entity.update(cx, |pages, cx| pages.save_as(window, cx))
                })
                .into_any_element()
            });

        let slips = [
            ("v3-home-template-project", first),
            ("v3-home-template-parts", second),
            ("v3-home-template-save", save.into_iter().collect()),
        ];
        let body =
            scroll_y("v3-home-template-page-scroll")
                .debug_selector(|| "v3-home-template-page-scroll".into())
                .size_full()
                .px(px(SIDE))
                .pt(px(6.0))
                .pb(px(touch::edge(cx) + FOOT))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .children(slips.into_iter().filter(|(_, rows)| !rows.is_empty()).map(
                    |(id, rows)| {
                        let mut body = div().w_full().flex().flex_col();
                        for (i, row) in rows.into_iter().enumerate() {
                            body = body.when(i > 0, |el| el.child(rule(p))).child(row);
                        }
                        div().flex_none().w_full().child(slip(id, theme, body))
                    },
                ));
        touch::Page::new(
            "v3-home-template-page",
            t(cx, keys::project_home::project_template::TITLE),
            t(cx, keys::shell_ui::BACK_PLAIN),
            move |window, cx| entity.update(cx, |pages, cx| pages.close(window, cx)),
        )
        .render(body, window, cx)
    }

    /// 写给 Agent: what the Agent is told in this project, in one field.
    fn agent(
        &self,
        home: &Entity<Home>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let entity = cx.entity();
        let (back, save) = (entity.clone(), entity);
        let (input, weak) = (
            home.read(cx).inline.agent_instructions.clone(),
            self.home.clone(),
        );
        let body = div()
            .size_full()
            .px(px(SIDE))
            .pt(px(6.0))
            .pb(px(touch::edge(cx) + 8.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                scroll_y("v3-home-agent-scroll")
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("v3-home-agent-instructions-input")
                            .debug_selector(|| "v3-home-agent-instructions-input".into())
                            .role(gpui::Role::TextInput)
                            .aria_label(t(cx, keys::template_editor::FOR_AGENT))
                            .w_full()
                            .child(input),
                    )
                    .children(failed(home, Field::Agent, window, cx)),
            )
            .child(
                Button::new("v3-home-agent-save", t(cx, keys::common::SAVE))
                    .primary()
                    .full_width()
                    .on_click(move |_, window, cx| {
                        weak.update(cx, |h, cx| h.save(Field::Agent, false, cx))
                            .ok();
                        save.update(cx, |pages, cx| pages.back(window, cx));
                    }),
            );
        touch::Page::new(
            "v3-home-agent-page",
            t(cx, keys::template_editor::FOR_AGENT),
            t(cx, keys::shell_ui::BACK_PLAIN),
            move |window, cx| back.update(cx, |pages, cx| pages.back(window, cx)),
        )
        .render(body, window, cx)
    }

    fn goal_card(
        &self,
        home: &Entity<Home>,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let field = self.goal?;
        let name = match field {
            Field::DailyTarget => keys::project_home::settings::DAILY_GOAL,
            _ => keys::project_home::settings::PROJECT_TARGET,
        };
        let entity = cx.entity();
        let leave = move |keep: bool| {
            let entity = entity.clone();
            move |window: &mut Window, cx: &mut App| {
                entity.update(cx, |pages, cx| pages.leave_goal(keep, window, cx))
            }
        };
        let (cancel, save) = (leave(false), leave(true));
        let content = card(t(cx, name), theme)
            .child(
                div()
                    .debug_selector(|| "v3-home-goal-input".into())
                    .child(goal_input(home, field, cx)),
            )
            .child(buttons(vec![
                Button::new("v3-home-goal-cancel", t(cx, keys::common::CANCEL))
                    .full_width()
                    .on_click(move |_, window, cx| cancel(window, cx))
                    .into_any_element(),
                Button::new("v3-home-goal-save", t(cx, keys::common::SAVE))
                    .primary()
                    .full_width()
                    .on_click(move |_, window, cx| save(window, cx))
                    .into_any_element(),
            ]));
        Some(touch::sheet(
            "v3-home-goal",
            content,
            Rc::new(leave(true)),
            window,
            cx,
        ))
    }
}

impl Render for HomePages {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(home) = self.home.upgrade() else {
            return div().into_any_element();
        };
        // The foot row is under these pages, so a card on one lies at the
        // window's own foot.
        let (head, edge) = (touch::head(cx), touch::edge(cx));
        touch::set_room(head, edge, edge, cx);
        let theme = Theme::of(window, cx);
        let over = match &self.over {
            None => None,
            Some(Over::Agent) => Some(self.agent(&home, window, cx)),
            Some(Over::Save(dialog)) => Some(dialog.clone().into_any_element()),
        };
        div()
            .absolute()
            .inset_0()
            .child(self.template(&home, &theme, window, cx))
            .children(over)
            .children(self.goal_card(&home, &theme, window, cx))
            .into_any_element()
    }
}

fn goal_input(home: &Entity<Home>, field: Field, cx: &App) -> Entity<TextField> {
    let inline = &home.read(cx).inline;
    match field {
        Field::DailyTarget => inline.daily_word_target.clone(),
        _ => inline.word_target.clone(),
    }
}

/// 「未能保存」 under what was refused.
fn failed(
    home: &Entity<Home>,
    field: Field,
    window: &mut Window,
    cx: &mut Context<HomePages>,
) -> Option<AnyElement> {
    home.update(cx, |h, cx| h.failed_line(field, window, cx))
}

/// One line of a page: its name at the left, what is added to it at the
/// right.
fn line(id: &'static str, name: SharedString, theme: &Theme) -> Stateful<Div> {
    let (p, s) = (theme.palette, theme.scale);
    div()
        .id(id)
        .debug_selector(move || id.into())
        .aria_label(name.clone())
        .w_full()
        .min_h(px(ROW))
        .py(px(9.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .font_role(Role::Ui)
        .type_px(s.body, s.line_body)
        .text_color(p.ink(1).solid())
        .child(div().flex_1().min_w(px(96.0)).child(name))
}

fn value(text: SharedString, theme: &Theme) -> Div {
    let (p, s) = (theme.palette, theme.scale);
    div()
        .min_w_0()
        .text_right()
        .type_px(s.secondary, s.line_body)
        .text_color(p.ink(3).solid())
        .child(text)
}

fn chevron(theme: &Theme) -> impl IntoElement {
    sand::icon(Icon::ChevronRight, 14.0, theme.palette.ink(3).solid())
}

/// A line that turns something on and off, wherever on it the press falls.
fn switch(
    id: &'static str,
    name: SharedString,
    on: bool,
    theme: &Theme,
    turn: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> AnyElement {
    line(id, name, theme)
        .role(gpui::Role::CheckBox)
        .aria_toggled(if on {
            gpui::Toggled::True
        } else {
            gpui::Toggled::False
        })
        .on_click(move |_, window, cx| turn(!on, window, cx))
        .child(Switch::new(SharedString::from(format!("{id}-switch")), on))
        .into_any_element()
}
