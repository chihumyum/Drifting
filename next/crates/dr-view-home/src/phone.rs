//! Project Home on a phone (`docs/rust-rewrite/phone.md`): one page of
//! white paper with the project's name, its synopsis and three numbers, and
//! under them 继续写, the Agent's cards, 全书, 作品设定 and one line,
//! 「项目模板」, that opens a page of its own (`phone_pages.rs`).
//!
//! What it shows and what it writes are the desktop's (`v3.rs`); only the
//! laying out is its own. The name and the synopsis are read here, not
//! typed in: opening Home never brings the keyboard up.

use std::rc::Rc;

use dr_i18n::{
    keys,
    number::{compact, grouped},
};
use dr_shell::{
    Settings, Workspace,
    book::Book,
    nav::{Open, Target},
    pages::{CardRows, PageViewHost},
    t,
    v3::sidebar::Sidebar,
    workspace::{Side, phone::stand::Stand},
};
use dr_ui::{
    Theme,
    components::{Button, MenuItem, paper, scroll_y},
    fonts::Role,
    glass::{self, Ground},
    sand::{self, Icon, KindMark, Readout},
    style::DrStyled,
    tokens::{Palette, surface},
    touch,
};
use dr_view_stats::LiveWords;
use dr_workspace::commands::v3::types::TabMount;
use gpui::{
    AnyElement, App, Context, Div, ElementId, Entity, Focusable as _, IntoElement, ParentElement,
    SharedString, Styled, WeakEntity, Window, div, prelude::*, px,
};

use crate::v3::{Home, RecentPage, Shown, lives_in};

/// The paper's margin, and the room over the name and under the last slip.
const SIDE: f32 = 26.0;
const TOP: f32 = 16.0;
const FOOT: f32 = 40.0;
/// A finger's target, and a row of a slip with a mark and a name in it.
pub(crate) const TARGET: f32 = 44.0;
pub(crate) const ROW: f32 = 54.0;

/// What lies over Home at the window's foot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HomeCard {
    /// 「添加字段」: the two fields that make one line of 作品设定.
    AddFact,
    /// A line of 作品设定, by its id: what can be done to it.
    Fact(String),
}

/// A slip on the page: paper with a hairline round it.
pub(crate) fn slip(id: &'static str, theme: &Theme, body: impl IntoElement) -> AnyElement {
    let p = theme.palette;
    glass::surface(
        Ground::flat(p.paper),
        paper::slip_box(id, p)
            .debug_selector(move || id.into())
            .gap(px(0.0))
            .px(px(theme.density.page().slip_pad_x))
            .child(body),
    )
    .into_any_element()
}

/// The line between two rows of one slip.
pub(crate) fn rule(p: &Palette) -> Div {
    div()
        .h(px(surface::HAIRLINE))
        .w_full()
        .bg(p.subtle_hairline())
}

/// A part of the page's name, with what can be done at its right.
fn header(name: SharedString, action: Option<AnyElement>, theme: &Theme) -> Div {
    div()
        .mt(px(14.0))
        .mb(px(2.0))
        .min_h(px(TARGET))
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(paper::label(name, theme).min_w_0().truncate())
        .children(action)
}

/// A word at a header's right, a finger's target high.
fn word(
    id: &'static str,
    label: SharedString,
    theme: &Theme,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let (p, s) = (theme.palette, theme.scale);
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .flex_none()
        .min_h(px(TARGET))
        .px(px(2.0))
        .flex()
        .items_center()
        .font_role(Role::Ui)
        .type_px(s.secondary, s.line_body)
        .text_color(p.ink(3).solid())
        .on_click(move |_, window, cx| on_click(window, cx))
        .child(label)
        .into_any_element()
}

/// One of the three numbers: the number and its small part, and a stroke or
/// a word under them.
fn number(
    id: &'static str,
    number: SharedString,
    small: Option<SharedString>,
    under: Option<AnyElement>,
    theme: &Theme,
) -> gpui::Stateful<Div> {
    let (p, s) = (theme.palette, theme.scale);
    div()
        .id(id)
        .debug_selector(move || id.into())
        .flex_none()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .flex_row()
                .items_baseline()
                .gap(px(if number.is_empty() { 0.0 } else { 4.0 }))
                .whitespace_nowrap()
                .child(
                    div()
                        .font_role(Role::Structure)
                        .tabular_nums()
                        .type_px(s.title + 9.0, s.line_title + 10.0)
                        .text_color(p.ink(1).solid())
                        .child(number),
                )
                .children(small.map(|small| {
                    let said = small.clone();
                    div()
                        .debug_selector(move || format!("{id}-{said}"))
                        .font_role(Role::Index)
                        .tabular_nums()
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.ink(4).solid())
                        .child(small)
                })),
        )
        .children(under)
}

/// Buttons side by side at a card's foot, each as wide as the others.
pub(crate) fn buttons(all: Vec<AnyElement>) -> Div {
    div()
        .w_full()
        .flex()
        .flex_row()
        .gap(px(8.0))
        .children(all.into_iter().map(|el| div().flex_1().min_w_0().child(el)))
}

/// A card with a name and something under it: what is typed in it, or what
/// can be done.
pub(crate) fn card(name: SharedString, theme: &Theme) -> Div {
    let (p, s) = (theme.palette, theme.scale);
    div()
        .w_full()
        .px(px(16.0))
        .pt(px(14.0))
        .pb(px(14.0))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            div()
                .font_role(Role::Structure)
                .type_px(s.emphasis, s.line_body)
                .text_color(p.ink(1).solid())
                .child(name),
        )
}

impl Home {
    fn show(&mut self, card: Option<HomeCard>, window: &mut Window, cx: &mut Context<Self>) {
        let typing = card == Some(HomeCard::AddFact);
        if self.card.take() == Some(HomeCard::AddFact) && !typing {
            // The keyboard goes with the fields.
            window.blur(cx);
        }
        self.card = card;
        if typing {
            window.focus(&self.fact_key.focus_handle(cx), cx);
        }
        cx.notify();
    }

    /// The card over Home, if one is up (tests).
    pub fn card(&self) -> Option<&HomeCard> {
        self.card.as_ref()
    }

    pub(crate) fn render_phone(
        &mut self,
        book: &Rc<Book>,
        shown: Shown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let name: SharedString = match book.name.trim() {
            "" => t(cx, keys::common::UNTITLED),
            name => name.to_owned().into(),
        };
        let mut column = div()
            .w_full()
            .min_w_0()
            .pt(px(touch::head(cx) + TOP))
            .px(px(SIDE))
            .pb(px(touch::foot(cx) + FOOT))
            .flex()
            .flex_col()
            .child(
                div()
                    .debug_selector(|| "v3-home-title".into())
                    .pr(px(dr_shell::workspace::phone::TITLE_CLEAR))
                    .font_role(Role::Structure)
                    .type_px(s.title + 14.0, s.line_title + 18.0)
                    .text_color(p.ink(1).solid())
                    .child(name),
            );
        let synopsis = self.inline.synopsis.read(cx).text();
        if !synopsis.trim().is_empty() {
            column = column.child(
                div()
                    .debug_selector(|| "v3-home-synopsis".into())
                    .mt(px(10.0))
                    .font_role(Role::Structure)
                    .type_px(s.emphasis, s.line_body + 6.0)
                    .text_color(p.ink(2).solid())
                    .child(synopsis),
            );
        }
        if self.error {
            let home = cx.weak_entity();
            column = column.child(div().mt(px(16.0)).flex().child(
                Button::new("v3-home-retry", t(cx, keys::manuscript_export::RETRY)).on_click(
                    move |_, _, cx| {
                        home.update(cx, |h, cx| {
                            h.stale = true;
                            cx.notify();
                        })
                        .ok();
                    },
                ),
            ));
        } else if shown.has_book && !self.inline.template_copy {
            column = column.child(self.phone_numbers(book, shown, &theme, cx));
        }

        let pages = self
            .loaded
            .as_ref()
            .map(|loaded| self.pages(book, loaded))
            .unwrap_or_default();
        if !pages.is_empty() {
            column = column.child(self.phone_continue(book, pages, shown.has_book, &theme, cx));
        }
        if let Some(cards) = self.agent_cards(window, cx) {
            column = column.child(div().mt(px(10.0)).w_full().child(cards));
        }
        if book.v3().is_some_and(|v| !v.roots.is_empty()) {
            column = column.child(self.phone_book(book, &theme, cx));
        }
        if !self.inline.template_copy && !book.id.is_empty() {
            column = column.child(self.phone_facts(&theme, cx));
        }
        if !book.id.is_empty() {
            column = column.child(self.phone_template(book, &theme, cx));
        }

        let card = self.phone_card(&theme, window, cx);
        scroll_y("project-home-v3")
            .debug_selector(|| "project-home-v3".into())
            .relative()
            .size_full()
            .bg(p.page.solid())
            .track_scroll(&self.scroll)
            .child(dr_ui::touch::settles("project-home-v3"))
            .child(glass::surface(Ground::flat(p.page), column))
            .children(card)
            .into_any_element()
    }

    /// 字数 over its stroke, 今日 and 连续, in one row while they fit.
    fn phone_numbers(
        &self,
        book: &Book,
        shown: Shown,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = Settings::locale(cx);
        let words = self
            .loaded
            .as_ref()
            .and_then(|loaded| loaded.book_words(LiveWords::read(cx)))
            .map(|m| m.words);
        let label = |text: SharedString| {
            let (p, s) = (theme.palette, theme.scale);
            div()
                .font_role(Role::Index)
                .type_px(s.caption, s.line_caption)
                .text_color(p.ink(4).solid())
                .child(text)
                .into_any_element()
        };
        // The goal is written short (10万, 100K): the three stand in one
        // row on the narrowest phone.
        let (count, small, said) = match words {
            None => {
                let counting = t(cx, keys::common::COUNTING);
                (counting.clone(), None, counting)
            }
            Some(total) => {
                let count = SharedString::from(grouped(total, locale));
                match shown.word_target {
                    Some(target) => (
                        count.clone(),
                        Some(SharedString::from(format!(
                            "/ {}",
                            dr_shell::strings::tf(
                                cx,
                                keys::project_home::WORDS,
                                &[("words", &compact(target as u64, locale))],
                            )
                        ))),
                        dr_shell::strings::tf(
                            cx,
                            keys::project_home::WORDS_OF_TARGET,
                            &[
                                ("words", &count),
                                ("target", &grouped(target as u64, locale)),
                            ],
                        ),
                    ),
                    None => (
                        count.clone(),
                        Some(t(cx, keys::common::WORDS)),
                        dr_shell::strings::tf(cx, keys::project_home::WORDS, &[("words", &count)]),
                    ),
                }
            }
        };
        let progress = words
            .zip(shown.word_target)
            .filter(|&(_, target)| target > 0)
            .map(|(total, target)| (total as f32 / target as f32).clamp(0.0, 1.0))
            .map(|value| {
                div()
                    .debug_selector(|| "v3-home-words-bar".into())
                    .mt(px(3.0))
                    .w_full()
                    .child(Readout::new("v3-home-words-bar", value).height(6.0))
                    .into_any_element()
            });
        let mut row = div()
            .debug_selector(|| "v3-home-numbers".into())
            .mt(px(22.0))
            .w_full()
            .flex()
            .flex_row()
            .flex_wrap()
            .justify_between()
            .items_start()
            .gap_x(px(12.0))
            .gap_y(px(12.0))
            .child(
                number("v3-home-words", count, small, progress, theme)
                    .role(gpui::Role::Label)
                    .aria_label(said),
            );
        if let Some(loaded) = &self.loaded {
            let today = dr_view_stats::model::today_words(
                &loaded.days,
                dr_view_stats::today_live(&book.id, cx),
            )
            .max(0) as u64;
            let streak = if today > 0 {
                loaded.days.streak_before + 1
            } else {
                0
            };
            let (streak, days) = crate::v3::streak_words(streak, cx);
            row = row
                .child(number(
                    "v3-home-today-count",
                    grouped(today, locale).into(),
                    shown
                        .daily_target
                        .map(|goal| format!("/ {}", grouped(goal as u64, locale)).into()),
                    Some(label(t(cx, keys::workspace_word_tally::TODAY))),
                    theme,
                ))
                .child(number(
                    "v3-home-streak",
                    streak,
                    Some(days),
                    Some(label(t(cx, keys::project_picker::heat::STREAK))),
                    theme,
                ));
        }
        row.into_any_element()
    }

    /// 继续写: a tap opens the page, a finger held shows its card.
    fn phone_continue(
        &self,
        book: &Rc<Book>,
        pages: Vec<RecentPage>,
        has_book: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (p, s) = (theme.palette, theme.scale);
        let whole = has_book
            .then(|| book.v3()?.roots.first().cloned())
            .flatten()
            .and_then(|root| root.parse::<dr_model::id::EntryId>().ok())
            .map(|root| {
                word(
                    "v3-home-open-whole-book",
                    t(cx, keys::shell_ui::OPEN_WHOLE_BOOK),
                    theme,
                    opener(self.ws.clone(), book.id.clone(), Target::Book(root)),
                )
            });
        let mut rows = div().w_full().flex().flex_col();
        for (i, page) in pages.into_iter().enumerate() {
            let (mark, color) = book.mark(&page.target);
            let mut mark = KindMark::new(
                ElementId::Name(format!("v3-home-continue-mark-{i}").into()),
                mark,
            );
            if let Some(color) = color {
                mark = mark.color(color);
            }
            let open = opener(self.ws.clone(), book.id.clone(), page.target.clone());
            let selector = format!("v3-home-continue-{i}-row");
            let place = lives_in(book, &page.target);
            let row = div()
                .id(ElementId::Name(format!("v3-home-continue-{i}").into()))
                .debug_selector(move || selector)
                .role(gpui::Role::Button)
                .aria_label(page.title.clone())
                .w_full()
                .min_w_0()
                .min_h(px(ROW))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .on_click(move |_, window, cx| open(window, cx))
                .child(mark)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_role(Role::Structure)
                        .type_px(s.body, s.line_body)
                        .text_color(p.ink(1).solid())
                        .child(page.title),
                )
                .children(place.map(|place| {
                    div()
                        .max_w(px(120.0))
                        .flex_none()
                        .truncate()
                        .font_role(Role::Ui)
                        .type_px(s.secondary, s.line_body)
                        .text_color(p.ink(3).solid())
                        .child(place)
                }));
            // An entry's own card, as its name in the left column has.
            let row = match (&page.target, self.ws.upgrade()) {
                (Target::Entry { .. }, Some(ws)) => dr_shell::workspace::page_hover_card(
                    format!("v3-home-continue-{i}-card"),
                    row,
                    &page.target,
                    &ws,
                    CardRows::default(),
                    cx,
                ),
                _ => row.into_any_element(),
            };
            rows = rows.when(i > 0, |el| el.child(rule(p))).child(row);
        }
        div()
            .debug_selector(|| "v3-home-continue".into())
            .w_full()
            .child(header(
                t(cx, keys::project_home::continue_::TITLE),
                whole,
                theme,
            ))
            .child(slip("v3-home-continue-slip", theme, rows))
            .into_any_element()
    }

    /// 全书: the top entries, two a row. One with a Tab in the left column
    /// opens that column at it; any other opens as it does anywhere.
    fn phone_book(&self, book: &Rc<Book>, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (p, s) = (theme.palette, theme.scale);
        let mut tiles = div().w_full().grid().grid_cols(2).gap(px(8.0));
        let v3 = book.v3().expect("the caller has a book");
        for id in &v3.roots {
            let Some(entry) = v3.entry(id) else {
                continue;
            };
            let target = Target::Entry {
                id: id.parse().expect("validated entry id"),
                module: None,
            };
            let (mark, color) = book.mark(&target);
            let mut mark =
                KindMark::new(ElementId::Name(format!("v3-home-mark-{id}").into()), mark);
            if let Some(color) = color {
                mark = mark.color(color);
            }
            let count = v3
                .levels
                .get(id)
                .map_or(0, |l| l.children.len() + l.members.len());
            let (ws, book_id, entry_id) = (self.ws.clone(), book.id.clone(), id.clone());
            let selector = format!("v3-home-entry-{id}");
            tiles = tiles.child(glass::surface(
                Ground::flat(p.paper),
                paper::slip_box(ElementId::Name(format!("v3-home-entry-{id}").into()), p)
                    .debug_selector(move || selector)
                    .role(gpui::Role::Button)
                    .aria_label(entry.title.clone())
                    .gap(px(2.0))
                    .min_h(px(74.0))
                    .px(px(13.0))
                    .pt(px(10.0))
                    .pb(px(11.0))
                    .on_click(move |_, window, cx| {
                        if let Some(ws) = ws.upgrade().filter(|ws| ws.read(cx).book_id == book_id) {
                            open_level(&ws, &entry_id, target.clone(), window, cx);
                        }
                    })
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .min_w_0()
                            .child(mark)
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_role(Role::Structure)
                                    .type_px(s.body, s.line_body)
                                    .text_color(p.ink(1).solid())
                                    .child(entry.title.clone()),
                            ),
                    )
                    .child(
                        div()
                            .font_role(Role::Structure)
                            .tabular_nums()
                            .type_px(s.title + 3.0, s.line_title + 4.0)
                            .text_color(p.ink(if count > 0 { 2 } else { 4 }).solid())
                            .child(count.to_string()),
                    ),
            ));
        }
        div()
            .debug_selector(|| "v3-home-book".into())
            .w_full()
            .child(header(t(cx, keys::project_home::book::TITLE), None, theme))
            .child(tiles)
            .into_any_element()
    }

    /// 作品设定: what was written, and 「添加字段」 at its right. A tap on a
    /// line shows what can be done to it.
    fn phone_facts(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (p, s) = (theme.palette, theme.scale);
        let home = cx.weak_entity();
        let show = move |card: HomeCard| {
            let home = home.clone();
            move |window: &mut Window, cx: &mut App| {
                home.update(cx, |h, cx| h.show(Some(card.clone()), window, cx))
                    .ok();
            }
        };
        let add = word(
            "v3-home-fact-add",
            t(cx, keys::shell_ui::ADD_FACT),
            theme,
            show(HomeCard::AddFact),
        );
        let mut rows = div().py(px(4.0)).w_full().flex().flex_col();
        for fact in &self.facts {
            let open = show(HomeCard::Fact(fact.id.clone()));
            let selector = format!("v3-home-fact-{}", fact.id);
            rows = rows.child(
                div()
                    .id(ElementId::Name(selector.clone().into()))
                    .debug_selector(move || selector)
                    .role(gpui::Role::Button)
                    .aria_label(format!("{} {}", fact.key, fact.value))
                    .w_full()
                    .min_h(px(TARGET))
                    .py(px(10.0))
                    .flex()
                    .flex_row()
                    // One line height in both: a name on two lines starts
                    // level with its value.
                    .items_start()
                    .gap(px(14.0))
                    .on_click(move |_, window, cx| open(window, cx))
                    .child(
                        div()
                            .w(px(64.0))
                            .flex_none()
                            .font_role(Role::Index)
                            .type_px(s.caption, s.line_body)
                            .text_color(p.ink(4).solid())
                            .child(fact.key.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_role(Role::Structure)
                            .type_px(s.body, s.line_body)
                            .text_color(p.ink(1).solid())
                            .child(fact.value.clone()),
                    ),
            );
        }
        div()
            .debug_selector(|| "v3-home-facts".into())
            .w_full()
            .child(header(
                t(cx, keys::shell_ui::PROJECT_FACTS),
                Some(add),
                theme,
            ))
            .when(!self.facts.is_empty(), |el| {
                el.child(slip("v3-home-facts-slip", theme, rows))
            })
            .into_any_element()
    }

    /// 项目模板: one line, where the project came from; its page has the
    /// rest.
    fn phone_template(&self, book: &Rc<Book>, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (p, s) = (theme.palette, theme.scale);
        let name = t(cx, keys::project_home::project_template::TITLE);
        let from = (!self.inline.template_copy)
            .then(|| crate::project_template::format_source_parts(book, cx))
            .flatten()
            .map(|(from, _, _)| from);
        let home = cx.weak_entity();
        let row = div()
            .id("v3-home-template-open")
            .debug_selector(|| "v3-home-template-open".into())
            .role(gpui::Role::Button)
            .aria_label(name.clone())
            .w_full()
            .min_h(px(ROW))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(12.0))
            .on_click(move |_, window, cx| crate::phone_pages::open(home.clone(), window, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_role(Role::Ui)
                    .type_px(s.body, s.line_body)
                    .text_color(p.ink(1).solid())
                    // A project made from nothing has only the page's name.
                    .child(from.unwrap_or_else(|| name.clone())),
            )
            .child(sand::icon(Icon::ChevronRight, 14.0, p.ink(3).solid()));
        div()
            .debug_selector(|| "v3-home-project-template".into())
            .w_full()
            .child(header(name, None, theme))
            .child(slip("v3-home-template-slip", theme, row))
            .into_any_element()
    }

    fn phone_card(
        &self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (p, s) = (theme.palette, theme.scale);
        let home: Entity<Home> = cx.entity();
        let close: touch::Close = {
            let home = home.clone();
            Rc::new(move |window, cx| home.update(cx, |h, cx| h.show(None, window, cx)))
        };
        let content = match self.card.as_ref()? {
            HomeCard::AddFact => {
                let ready = !self.fact_key.read(cx).text().trim().is_empty();
                let cancel = close.clone();
                card(t(cx, keys::shell_ui::PROJECT_FACTS), theme)
                    .child(self.fact_key.clone())
                    .child(self.fact_value.clone())
                    .child(buttons(vec![
                        Button::new("v3-home-fact-cancel", t(cx, keys::common::CANCEL))
                            .full_width()
                            .on_click(move |_, window, cx| cancel(window, cx))
                            .into_any_element(),
                        Button::new("v3-home-fact-put", t(cx, keys::shell_ui::ADD_FACT))
                            .primary()
                            .full_width()
                            .disabled(!ready)
                            .on_click(move |_, window, cx| {
                                home.update(cx, |h, cx| {
                                    h.add_fact(cx);
                                    h.show(None, window, cx);
                                })
                            })
                            .into_any_element(),
                    ]))
            }
            HomeCard::Fact(id) => {
                let fact = self.facts.iter().find(|f| &f.id == id)?;
                let id = fact.id.clone();
                card(fact.key.clone().into(), theme)
                    .pb(px(6.0))
                    .child(
                        div()
                            .font_role(Role::Structure)
                            .type_px(s.body, s.line_body)
                            .text_color(p.ink(2).solid())
                            .child(fact.value.clone()),
                    )
                    .child(
                        div().mx(px(-16.0)).child(
                            MenuItem::new(
                                "v3-home-fact-remove",
                                Icon::Trash,
                                t(cx, keys::common::DELETE),
                            )
                            .danger()
                            .on_click(move |_, window, cx| {
                                home.update(cx, |h, cx| {
                                    h.show(None, window, cx);
                                    h.remove_fact(id.clone(), cx);
                                })
                            }),
                        ),
                    )
            }
        };
        Some(touch::sheet("v3-home-card", content, close, window, cx))
    }
}

/// Opens `target` in the workspace while it still shows `book`.
fn opener(
    ws: WeakEntity<Workspace>,
    book: String,
    target: Target,
) -> impl Fn(&mut Window, &mut App) + 'static {
    move |_, cx| {
        ws.update(cx, |ws, cx| {
            if ws.book_id == book {
                ws.open(target.clone(), Open::KEEP, cx);
            }
        })
        .ok();
    }
}

/// The left column at the Tab `entry` has; without one, the entry's page.
fn open_level(
    shell: &Entity<Workspace>,
    entry: &str,
    target: Target,
    window: &mut Window,
    cx: &mut App,
) {
    let column = shell.update(cx, |ws, cx| {
        let mounted = ws.book.v3().is_some_and(|v| {
            v.project
                .tabs
                .iter()
                .any(|tab| matches!(&tab.mount, TabMount::Entry { entry: e } if e == entry))
        });
        let Some(library) = ws.library.clone().filter(|_| mounted) else {
            ws.open(target, Open::KEEP, cx);
            return None;
        };
        // The column is made when it is first drawn, which on a phone may
        // not have been yet.
        let host = PageViewHost {
            workspace: cx.weak_entity(),
            library,
            book_id: ws.book_id.clone(),
            book: ws.book.clone(),
        };
        let column = ws
            .v3_sidebar
            .get_or_insert_with(|| cx.new(|cx| Sidebar::new(host, cx)));
        Some(column.clone())
    });
    let Some(column) = column else { return };
    column.update(cx, |column, cx| column.select(entry, cx));
    shell.update(cx, |ws, cx| {
        ws.stand_at(Stand::Side(Side::Left), window, cx);
    });
}
