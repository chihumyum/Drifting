//! Versioned Project Home, on the desk (r1204 H, [`crate::desk`]): the
//! book's name and synopsis, three large numbers, and the slips under them.
//! New entries are made from the dock's ＋ (its own new page), not here: the
//! row of the templates' 「新建……」 buttons Home had is gone with the
//! dialog it opened (题三; 「三题整窗原型全部按照你的推荐来」).

use std::{cell::Cell, rc::Rc};

use dr_i18n::{Locale, keys, number::grouped};
use dr_shell::{
    Services, Settings, Workspace,
    book::Book,
    hint,
    nav::{Open, Target},
    t,
    workspace::EditorLook,
};
use dr_ui::{
    Theme,
    components::{Button, PanelIconButton, scroll_y},
    fonts::{Role, weight},
    glass::{self, Ground},
    input::{
        TextArea,
        field::{FieldEvent, TextField},
        tab_through,
    },
    sand::{Icon, KindMark, Readout},
    style::DrStyled,
    tokens::radius,
};
use dr_view_stats::{
    LiveWords,
    v3::{Loaded, Scope},
};
use dr_workspace::{Actor, Workspace as Library, WsError, dto::FieldInfo};
use gpui::{
    AnyElement, AppContext as _, Context, ElementId, Entity, Focusable, IntoElement, ParentElement,
    Render, ScrollHandle, SharedString, Styled, Subscription, Task, WeakEntity, Window, canvas,
    div, prelude::*, px,
};

use crate::desk;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentPage {
    pub target: Target,
    pub title: String,
}

/// The last four pages, each entry once, by the way it was last opened
/// (the module that was selected).
pub fn recent(lib: &Library, book: &Book) -> Result<Vec<RecentPage>, WsError> {
    let Some(v3) = book.v3() else {
        return Ok(Vec::new());
    };
    let result = lib.call(
        &Actor::User,
        "recent.list",
        serde_json::json!({"book":book.id}),
    )?;
    let rows = result["output"]
        .as_array()
        .ok_or_else(|| WsError::Internal("recent.list did not return an array".into()))?;
    let mut seen = std::collections::HashSet::new();
    Ok(rows
        .iter()
        .filter(|row| seen.insert(row["target"]["id"].as_str()))
        .filter_map(|row| {
            if row["book"].as_str()? != book.id {
                return None;
            }
            let raw = &row["target"];
            let id = raw["id"].as_str()?;
            match raw["kind"].as_str()? {
                "entry" => Some(RecentPage {
                    target: Target::Entry {
                        id: id.parse().ok()?,
                        module: raw["module"].as_str().map(str::parse).transpose().ok()?,
                    },
                    title: v3.entry(id)?.title.clone(),
                }),
                "material" => Some(RecentPage {
                    target: Target::Material(id.parse().ok()?),
                    title: book
                        .material_items()
                        .iter()
                        .find(|m| m.id == id)?
                        .title
                        .clone(),
                }),
                _ => None,
            }
        })
        .take(4)
        .collect())
}

pub struct Home {
    pub(crate) ws: WeakEntity<Workspace>,
    pub(crate) lib: Option<Library>,
    /// The book the page's numbers ([`Self::loaded`]) are read from.
    pub(crate) source: Option<Rc<Book>>,
    pub loaded: Option<Loaded>,
    recent: Vec<RecentPage>,
    pub(crate) facts: Vec<FieldInfo>,
    pub(crate) fact_key: Entity<TextField>,
    pub(crate) fact_value: Entity<TextField>,
    /// What lies over Home at the foot of a phone's window (`phone.rs`).
    pub(crate) card: Option<crate::phone::HomeCard>,
    task: Option<Task<()>>,
    generation: u64,
    pub(crate) stale: bool,
    pub(crate) error: bool,
    pub(crate) inline: crate::project_template::InlineState,
    pub(crate) agent_cards: crate::agent_cards::HomeAgentCards,
    /// Home's width as last drawn (0 before its first frame), for how the
    /// slips lie ([`desk::room`]).
    width: Rc<Cell<f32>>,
    /// Home's scroll, which the wheel over the desk beside it moves too
    /// (r1205 F2, `dr_shell::pages::scroll_with_desk`).
    pub(crate) scroll: ScrollHandle,
    _events: Option<dr_workspace::Subscription>,
    _live: Vec<Subscription>,
}

impl Home {
    /// How many times Home has started reading the book's numbers (for tests).
    pub fn reads(&self) -> u64 {
        self.generation
    }

    /// Current `成书` (`project.book`) state synced or optimistically flipped on Home.
    pub fn has_book(&self) -> bool {
        self.inline.has_book
    }

    /// Whether the book shown is a template's working copy (编辑模板的工作区,
    /// DW's `Workspace::is_working_copy`): Home then draws no source row, no
    /// 「另存为项目模板」 and no word lines at the top.
    pub fn template_workspace(&self) -> bool {
        self.inline.template_copy
    }

    pub fn title_input(&self) -> &Entity<TextArea> {
        &self.inline.title
    }

    pub fn synopsis_input(&self) -> &Entity<TextArea> {
        &self.inline.synopsis
    }

    pub fn word_target_input(&self) -> &Entity<TextField> {
        &self.inline.word_target
    }

    pub fn daily_word_target_input(&self) -> &Entity<TextField> {
        &self.inline.daily_word_target
    }

    pub fn agent_name_input(&self) -> &Entity<TextField> {
        &self.inline.agent_name
    }

    pub fn agent_description_input(&self) -> &Entity<TextField> {
        &self.inline.agent_description
    }

    pub fn agent_instructions_input(&self) -> &Entity<TextArea> {
        &self.inline.agent_instructions
    }

    pub fn new(ws: WeakEntity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let lib = cx.try_global::<Services>().and_then(|s| s.library.clone());
        let (inline, mut live) = crate::project_template::InlineState::new(window, cx);
        // Its fields are stored as an entry page's title is: through the
        // shell's release gate.
        if let Some(lib) = &lib {
            dr_view_page::settlement::register(lib, window.window_handle(), cx);
        }
        live.push(cx.observe_global::<crate::PendingTitleFocus>(|_, cx| cx.notify()));
        live.push(cx.observe_global::<dr_view_stats::WritingDaysChanged>(|_, cx| cx.notify()));
        live.push(cx.observe_global::<LiveWords>(|_, cx| cx.notify()));
        cx.defer_in(window, |h, window, cx| {
            if let Some(ws) = h.ws.upgrade() {
                let book = ws.read(cx).book.clone();
                h.sync_book(&book, cx);
                h._live.push(cx.observe_in(&ws, window, |h, ws, _, cx| {
                    let book = ws.read(cx).book.clone();
                    let changed = h.source.as_ref().is_none_or(|s| !Rc::ptr_eq(s, &book))
                        || book
                            .v3()
                            .is_some_and(|v| h.inline.synced_revision() != v.revision);
                    if changed {
                        h.sync_book(&book, cx);
                        cx.notify();
                    }
                }));
            }
        });
        let fact_key_ph = hint(keys::shell_ui::FACT_KEY_PLACEHOLDER);
        let fact_val_ph = hint(keys::shell_ui::FACT_VALUE_PLACEHOLDER);
        // A finger's fields are full size.
        let phone = dr_ui::touch::is_phone(cx);
        let sized = move |field: TextField| if phone { field } else { field.small() };
        let fact_key = cx.new(|cx| {
            sized(TextField::new("v3-home-fact-key", window, cx).placeholder(fact_key_ph))
        });
        let fact_value = cx.new(|cx| {
            sized(TextField::new("v3-home-fact-value", window, cx).placeholder(fact_val_ph))
        });
        live.push(cx.subscribe_in(&fact_value, window, |h, _, ev, _, cx| {
            if matches!(ev, FieldEvent::Submitted(_)) {
                h.add_fact(cx);
                h.card = None;
            }
        }));
        let mut this = Self {
            ws,
            lib,
            source: None,
            loaded: None,
            recent: Vec::new(),
            facts: Vec::new(),
            fact_key,
            fact_value,
            card: None,
            task: None,
            generation: 0,
            stale: false,
            error: false,
            inline,
            agent_cards: Default::default(),
            width: Rc::new(Cell::new(0.0)),
            scroll: ScrollHandle::new(),
            _events: None,
            _live: live,
        };
        if let Some(lib) = &this.lib {
            let (tx, mut rx) = futures::channel::mpsc::unbounded();
            this._events = Some(lib.subscribe(move |event| {
                let book = match event {
                    dr_workspace::WsEvent::Prose(p) => p.book.as_ref().map(ToString::to_string),
                    // The words of a document that has text (not the book
                    // document's own, always empty, index row).
                    dr_workspace::WsEvent::Local(c) if dr_workspace::is_text_index(c) => {
                        Some(String::new())
                    }
                    dr_workspace::WsEvent::Local(c) if c.table == "recent" => Some(c.key.clone()),
                    // Another device's words for today. A writing day is no
                    // change to the book document (the shell does not read
                    // the book again for it); it comes here.
                    dr_workspace::WsEvent::Stats(s) => Some(s.book.to_string()),
                    _ => None,
                };
                if let Some(book) = book {
                    let _ = tx.unbounded_send(book);
                }
            }));
            cx.spawn(async move |this, cx| {
                use futures::StreamExt as _;
                while let Some(book) = rx.next().await {
                    if this
                        .update(cx, |h, cx| {
                            if h.source
                                .as_ref()
                                .is_some_and(|b| book.is_empty() || b.id == book)
                            {
                                h.stale = true;
                                cx.notify();
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        this
    }

    fn reload(&mut self, book: Rc<Book>, cx: &mut Context<Self>) {
        // While the shell lets go of the library no new read takes it up
        // (the page is let go of next).
        if dr_shell::release::is_releasing(cx) {
            return;
        }
        let Some(lib) = self.lib.clone() else {
            return;
        };
        if self.source.as_ref().is_none_or(|old| old.id != book.id) {
            self.loaded = None;
            self.recent.clear();
            self.facts.clear();
            dr_view_stats::track_book(&book.id, cx);
        }
        self.source = Some(book.clone());
        self.stale = false;
        self.error = false;
        self.generation += 1;
        let generation = self.generation;
        let id = book.id.clone();
        let today = dr_model::Day::parse(&crate::today(cx).to_string()).expect("valid local day");
        self.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(60))
                .await;
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    let data = dr_view_stats::v3::load_at(&lib, &id, Scope::Book, &today)?;
                    let book = Book::load(&lib, &id)?;
                    let facts: Vec<FieldInfo> = lib
                        .call(&Actor::User, "fact.list", serde_json::json!({"book": &id}))
                        .ok()
                        .and_then(|v| v["output"].as_array().cloned())
                        .map(|arr| {
                            arr.into_iter()
                                .filter_map(|item| {
                                    Some(FieldInfo {
                                        id: item["id"].as_str()?.to_owned(),
                                        key: item["key"].as_str()?.to_owned(),
                                        value: item["value"].as_str().unwrap_or("").to_owned(),
                                        pos: item["pos"].as_str().map(str::to_owned),
                                    })
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    Ok::<_, WsError>((data, recent(&lib, &book)?, facts))
                })
                .await;
            this.update(cx, |h, cx| {
                if generation != h.generation {
                    return;
                }
                h.task = None;
                match loaded {
                    Ok((loaded, recent, facts)) => {
                        h.loaded = Some(loaded);
                        h.recent = recent;
                        h.facts = facts;
                        h.sync_synopsis(cx);
                    }
                    Err(error) => {
                        log::warn!("v3 home read failed: {error}");
                        h.loaded = None;
                        h.error = true;
                    }
                }
                cx.notify();
            })
            .ok();
        }));
    }

    pub(crate) fn add_fact(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.clone() else {
            return;
        };
        let Some(book) = self.source.as_ref().map(|b| b.id.clone()) else {
            return;
        };
        let key = self.fact_key.read(cx).text().trim().to_owned();
        let value = self.fact_value.read(cx).text().trim().to_owned();
        if key.is_empty() {
            return;
        }
        self.fact_key.update(cx, |f, cx| f.set_text("", cx));
        self.fact_value.update(cx, |f, cx| f.set_text("", cx));
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    lib.call(
                        &Actor::User,
                        "fact.put",
                        serde_json::json!({ "book": book, "key": key, "value": value }),
                    )
                })
                .await;
            if let Err(err) = res {
                log::warn!("fact.put failed: {err}");
            } else {
                let _ = this.update(cx, |h, cx| {
                    h.stale = true;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(crate) fn remove_fact(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.clone() else {
            return;
        };
        let Some(book) = self.source.as_ref().map(|b| b.id.clone()) else {
            return;
        };
        self.facts.retain(|f| f.id != id);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    lib.call(
                        &Actor::User,
                        "fact.remove",
                        serde_json::json!({ "book": book, "id": id }),
                    )
                })
                .await;
            if let Err(err) = res {
                log::warn!("fact.remove failed: {err}");
                let _ = this.update(cx, |h, cx| {
                    h.stale = true;
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

/// What the project says of itself, as Home shows it now: a book or not,
/// and its two goals.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shown {
    pub has_book: bool,
    pub word_target: Option<i64>,
    pub daily_target: Option<i64>,
}

/// Where a page lives (the level it is filed under), written at the end of
/// its 继续写 row; nothing for a page at the top or a material.
pub(crate) fn lives_in(book: &Book, target: &Target) -> Option<SharedString> {
    let Target::Entry { id, .. } = target else {
        return None;
    };
    let v = book.v3()?;
    let parent = v.entry(id.as_ref())?.parent.clone()?;
    let title = v.entry(&parent)?.title.trim().to_owned();
    (!title.is_empty()).then(|| title.into())
}

/// One of the three large numbers: the number, a small part after it, and
/// under it a label or a stroke. Without a number the small part stands
/// where it would, on its line.
fn big_number(
    id: &'static str,
    number: SharedString,
    small: Option<SharedString>,
    under: Option<AnyElement>,
    theme: &Theme,
) -> gpui::Stateful<gpui::Div> {
    let (p, s) = (theme.palette, theme.scale);
    div()
        .id(id)
        .debug_selector(move || id.into())
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_baseline()
                .gap(px(if number.is_empty() { 0.0 } else { 6.0 }))
                .child(
                    div()
                        .debug_selector(move || format!("{id}-number"))
                        .font_role(Role::Structure)
                        .weight(weight::BOLD)
                        .tabular_nums()
                        .type_px(s.title + 14.0, s.line_title + 12.0)
                        .text_color(p.ink(1).solid())
                        .whitespace_nowrap()
                        .child(number),
                )
                .children(small.map(|small| {
                    let said = small.clone();
                    div()
                        .debug_selector(move || format!("{id}-{said}"))
                        .font_role(Role::Index)
                        .tabular_nums()
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.ink(3).solid())
                        .whitespace_nowrap()
                        .child(small)
                })),
        )
        .children(under)
}

/// The days written in a row, ending today, as a number and what stands
/// after it; on a day without words, only that nothing is written yet.
pub(crate) fn streak_words(streak: u32, cx: &gpui::App) -> (SharedString, SharedString) {
    match streak {
        0 => (
            SharedString::default(),
            t(cx, keys::project_picker::heat::NOT_YET_TODAY),
        ),
        n => (
            n.to_string().into(),
            t(cx, keys::project_picker::heat::DAYS_UNIT),
        ),
    }
}

fn big_label(text: SharedString, theme: &Theme) -> AnyElement {
    let (p, s) = (theme.palette, theme.scale);
    div()
        .font_role(Role::Index)
        .type_px(s.caption, s.line_caption)
        .text_color(p.ink(4).solid())
        .child(text)
        .into_any_element()
}

impl Home {
    /// Home's width as last drawn (0 before its first frame) and what it
    /// makes of it: the room kept at each side, and whether the slips are
    /// one column.
    fn room(&self, cx: &gpui::App) -> (f32, bool) {
        desk::room(self.width.get(), EditorLook::read(cx).page_width)
    }

    fn shown(&self, book: &Book) -> Shown {
        let synced_this_book = !book.id.is_empty() && self.inline.synced_book_id == book.id;
        let has_book = if synced_this_book {
            self.inline.has_book
        } else {
            self.loaded
                .as_ref()
                .map(|d| d.has_book)
                .or_else(|| book.v3().map(|v| v.project.book.is_some()))
                .unwrap_or(true)
        };
        let word_target = if synced_this_book {
            (self.inline.targets_base[0] > 0).then_some(self.inline.targets_base[0])
        } else {
            self.loaded
                .as_ref()
                .and_then(|s| s.word_target)
                .filter(|n| *n > 0)
        };
        let daily_target = if synced_this_book {
            (self.inline.targets_base[1] > 0).then_some(self.inline.targets_base[1])
        } else {
            self.loaded
                .as_ref()
                .and_then(|s| s.daily_word_target)
                .filter(|n| *n > 0)
        };
        Shown {
            has_book,
            word_target,
            daily_target,
        }
    }

    /// 字数 (with a stroke for the book's progress), 今日, 连续.
    #[allow(clippy::too_many_arguments)]
    fn numbers(
        &self,
        book: &Book,
        words: Option<u64>,
        word_target: Option<i64>,
        daily_target: Option<i64>,
        locale: Locale,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let unit = t(cx, keys::common::WORDS);
        let (words_number, words_small, words_label) = match words {
            Some(total) => {
                let shown = grouped(total, locale);
                let label = match word_target {
                    Some(target) => dr_shell::strings::tf(
                        cx,
                        keys::project_home::WORDS_OF_TARGET,
                        &[
                            ("words", &shown),
                            ("target", &grouped(target as u64, locale)),
                        ],
                    ),
                    None => {
                        dr_shell::strings::tf(cx, keys::project_home::WORDS, &[("words", &shown)])
                    }
                };
                let small: SharedString = match word_target {
                    Some(target) => format!("/ {} {unit}", grouped(target as u64, locale)).into(),
                    None => unit.clone(),
                };
                (SharedString::from(shown), Some(small), label)
            }
            None => {
                let counting = t(cx, keys::common::COUNTING);
                (counting.clone(), None, counting)
            }
        };
        let progress = words
            .zip(word_target)
            .filter(|&(_, target)| target > 0)
            .map(|(total, target)| (total as f32 / target as f32).clamp(0.0, 1.0))
            .map(|value| {
                div()
                    .debug_selector(|| "v3-home-words-bar".into())
                    .w(px(220.0))
                    .child(Readout::new("v3-home-words-bar", value).height(6.0))
                    .into_any_element()
            });
        let page = theme.density.page();
        let mut row = div()
            .debug_selector(|| "v3-home-numbers".into())
            .mt(px(page.card_gap - 4.0))
            .flex()
            .flex_row()
            .flex_wrap()
            .items_end()
            .gap_x(px(page.page_inset))
            .gap_y(px(page.card_gap + 2.0))
            .child(
                big_number("v3-home-words", words_number, words_small, progress, theme)
                    .role(gpui::Role::Label)
                    .aria_label(words_label),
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
            let not_yet = t(cx, keys::project_picker::heat::NOT_YET_TODAY);
            let sentence = match daily_target {
                _ if streak == 0 => {
                    let goal = daily_target
                        .map(|goal| format!(" / {}", grouped(goal as u64, locale)))
                        .unwrap_or_default();
                    let label = t(cx, keys::workspace_word_tally::TODAY);
                    format!("{label} {}{goal} · {not_yet}", grouped(today, locale)).into()
                }
                Some(goal) => dr_shell::strings::tf(
                    cx,
                    keys::project_home::TODAY,
                    &[
                        ("today", &grouped(today, locale)),
                        ("goal", &grouped(goal as u64, locale)),
                        ("streak", &streak),
                    ],
                ),
                None => dr_shell::strings::tf(
                    cx,
                    keys::project_home::TODAY_NO_GOAL,
                    &[("today", &grouped(today, locale)), ("streak", &streak)],
                ),
            };
            let goal = daily_target
                .map(|g| SharedString::from(format!("/ {}", grouped(g as u64, locale))));
            let today_label = t(cx, keys::workspace_word_tally::TODAY);
            let streak_label = t(cx, keys::project_picker::heat::STREAK);
            let (streak, days) = streak_words(streak, cx);
            row = row.child(
                div()
                    .id("v3-home-today")
                    .debug_selector(|| "v3-home-today".into())
                    .role(gpui::Role::Label)
                    .aria_label(sentence)
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_end()
                    .gap_x(px(page.page_inset))
                    .gap_y(px(page.card_gap + 2.0))
                    .child(big_number(
                        "v3-home-today-count",
                        grouped(today, locale).into(),
                        goal,
                        Some(big_label(today_label, theme)),
                        theme,
                    ))
                    .child(big_number(
                        "v3-home-streak",
                        streak,
                        Some(days),
                        Some(big_label(streak_label, theme)),
                        theme,
                    )),
            );
        }
        row.into_any_element()
    }

    /// The pages to continue: the ones last opened here, or else the page
    /// last written.
    pub(crate) fn pages(&self, book: &Book, loaded: &Loaded) -> Vec<RecentPage> {
        let mut pages = self.recent.clone();
        if pages.is_empty() {
            let first = loaded
                .documents
                .iter()
                .filter_map(|d| Some((d, book.v3()?.entry(d.entry.as_deref()?)?)))
                .max_by_key(|(_, entry)| entry.updated_at.or(entry.created_at));
            if let Some((doc, entry)) = first {
                pages.push(RecentPage {
                    target: Target::Entry {
                        id: entry.id.parse().expect("validated entry id"),
                        module: doc
                            .module
                            .as_deref()
                            .map(str::parse)
                            .transpose()
                            .expect("validated module id"),
                    },
                    title: entry.title.clone(),
                });
            } else if let Some(entry) = book.v3().and_then(|v| {
                v.entries
                    .iter()
                    .filter(|e| {
                        v.is_content(&e.id) && {
                            let mut cur = e.parent.as_deref();
                            let mut seen = std::collections::BTreeSet::new();
                            loop {
                                let Some(pid) = cur else { break true };
                                if !seen.insert(pid) {
                                    break false;
                                }
                                let Some(p) = v.entry(pid) else { break false };
                                cur = p.parent.as_deref();
                            }
                        }
                    })
                    .max_by_key(|e| e.updated_at.or(e.created_at))
            }) {
                pages.push(RecentPage {
                    target: Target::Entry {
                        id: entry.id.parse().expect("validated entry id"),
                        module: None,
                    },
                    title: entry.title.clone(),
                });
            }
        }
        pages
    }

    /// 继续写: its label with 通览全书, and a slip of the pages.
    fn continue_module(
        &self,
        book: &Rc<Book>,
        pages: Vec<RecentPage>,
        has_book: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (p, s) = (theme.palette, theme.scale);
        let (page_space, rail) = (theme.density.page(), theme.density.rail());
        let whole_btn = has_book
            .then(|| book.v3()?.roots.first().cloned())
            .flatten()
            .and_then(|root| root.parse::<dr_model::id::EntryId>().ok())
            .map(|root_id| {
                let ws = self.ws.clone();
                let expected_book = book.id.clone();
                Button::new(
                    "v3-home-open-whole-book",
                    t(cx, keys::shell_ui::OPEN_WHOLE_BOOK),
                )
                .text()
                .small()
                .icon(Icon::OpenBook)
                .on_click(move |_, _, cx| {
                    ws.update(cx, |ws, cx| {
                        if ws.book_id == expected_book {
                            ws.open(Target::Book(root_id.clone()), Open::KEEP, cx);
                        }
                    })
                    .ok();
                })
                .into_any_element()
            });
        let mut rows = div().w_full().flex().flex_col();
        for (i, page) in pages.into_iter().enumerate() {
            let ws = self.ws.clone();
            let expected_book = book.id.clone();
            let (mark, color) = book.mark(&page.target);
            let mut km = KindMark::new(
                ElementId::Name(format!("v3-home-continue-mark-{i}").into()),
                mark,
            );
            if let Some(c) = color {
                km = km.color(c);
            }
            let place = lives_in(book, &page.target);
            let row_selector = format!("v3-home-continue-{i}-row");
            let btn_selector = format!("v3-home-continue-{i}");
            let place_selector = format!("v3-home-continue-{i}-place");
            rows = rows.child(
                div()
                    .id(ElementId::Name(format!("v3-home-continue-{i}").into()))
                    .debug_selector(move || row_selector)
                    .role(gpui::Role::Button)
                    .aria_label(page.title.clone())
                    .w_full()
                    .min_w_0()
                    .min_h(px(34.0 - page_space.rail_row_less))
                    .rounded(px(radius::SM))
                    .cursor_pointer()
                    .hover(move |st| st.bg(p.wash_hover()))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(rail.card_pad_x))
                    .on_click(move |_, _, cx| {
                        ws.update(cx, |ws, cx| {
                            if ws.book_id == expected_book {
                                ws.open(page.target.clone(), Open::KEEP, cx);
                            }
                        })
                        .ok();
                    })
                    .child(km)
                    .child(
                        div()
                            .debug_selector(move || btn_selector)
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .font_role(Role::Structure)
                            .weight(weight::BOLD)
                            .type_px(s.body, s.line_body)
                            .text_color(p.ink(1).solid())
                            .child(page.title),
                    )
                    .children(place.map(|place| {
                        div()
                            .debug_selector(move || place_selector)
                            .ml_auto()
                            .flex_none()
                            .whitespace_nowrap()
                            .font_role(Role::Index)
                            .type_px(s.caption, s.line_caption)
                            .text_color(p.ink(4).solid())
                            .child(place)
                    })),
            );
        }
        desk::module(
            "v3-home-continue",
            t(cx, keys::project_home::continue_::TITLE),
            whole_btn,
            rows,
            theme,
        )
        .into_any_element()
    }

    /// 全书: the book's top entries as tiles, each with how many entries are
    /// under it or attached to it.
    fn book_module(&self, book: &Rc<Book>, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (p, s, rail) = (theme.palette, theme.scale, theme.density.rail());
        let mut tiles = div().w_full().grid().grid_cols(2).gap(px(rail.item_gap));
        if let Some(v3) = book.v3() {
            for id in &v3.roots {
                let Some(entry) = v3.entry(id) else {
                    continue;
                };
                let target = Target::Entry {
                    id: id.parse().expect("validated entry id"),
                    module: None,
                };
                let ws = self.ws.clone();
                let (mark, color) = book.mark(&target);
                let mut km =
                    KindMark::new(ElementId::Name(format!("v3-home-mark-{id}").into()), mark);
                if let Some(c) = color {
                    km = km.color(c);
                }
                let child_count = v3
                    .levels
                    .get(id)
                    .map_or(0, |l| l.children.len() + l.members.len());
                let selector = format!("v3-home-entry-{id}");
                let tile_body = div()
                    .id(ElementId::Name(format!("v3-home-entry-{id}").into()))
                    .debug_selector(move || selector)
                    .role(gpui::Role::Button)
                    .aria_label(entry.title.clone())
                    .w_full()
                    .h_full()
                    .px(px(rail.pad_x))
                    .py(px(rail.pad_y))
                    .flex()
                    .flex_col()
                    .gap(px(rail.item_gap))
                    .cursor_pointer()
                    .hover(move |st| st.bg(p.wash_hover()))
                    .on_click(move |_, _, cx| {
                        ws.update(cx, |ws, cx| ws.open(target.clone(), Open::KEEP, cx))
                            .ok();
                    })
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .min_w_0()
                            .child(km)
                            .child(
                                div()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .font_role(Role::Structure)
                                    .weight(weight::BOLD)
                                    .type_px(s.secondary, s.line_body)
                                    .text_color(p.ink(1).solid())
                                    .child(entry.title.clone()),
                            ),
                    )
                    .when(child_count > 0, |el| {
                        el.child(
                            div()
                                .font_role(Role::Structure)
                                .weight(weight::BOLD)
                                .tabular_nums()
                                .type_px(s.title + 2.0, s.line_title)
                                .text_color(p.ink(2).solid())
                                .child(child_count.to_string()),
                        )
                    });
                tiles = tiles.child(desk::tile(tile_body, p));
            }
        }
        desk::module(
            "v3-home-book",
            t(cx, keys::project_home::book::TITLE),
            None,
            tiles,
            theme,
        )
        .into_any_element()
    }

    /// 作品设定 (`fact.list` / `fact.put` / `fact.remove`): a two-column
    /// table and the row that adds one.
    fn facts_module(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (p, s) = (theme.palette, theme.scale);
        let (page, rail) = (theme.density.page(), theme.density.rail());
        let mut body = div()
            .id("v3-home-facts")
            .w_full()
            .flex()
            .flex_col()
            .gap(px(rail.card_pad_y));
        for fact in self.facts.clone() {
            let fid = fact.id.clone();
            body = body.child(
                div()
                    .flex()
                    .flex_row()
                    .items_baseline()
                    .gap(px(page.card_gap))
                    .child(
                        div()
                            .w(px(72.0))
                            .flex_none()
                            .font_role(Role::Index)
                            .type_px(s.caption, s.line_body)
                            .text_color(p.ink(4).solid())
                            .truncate()
                            .child(fact.key),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_role(Role::Structure)
                            .weight(weight::BOLD)
                            .type_px(s.secondary, s.line_body)
                            .text_color(p.ink(1).solid())
                            .child(fact.value),
                    )
                    .child(
                        PanelIconButton::new(
                            ElementId::Name(format!("v3-home-fact-del-{}", fact.id).into()),
                            Icon::Close,
                        )
                        .label(t(cx, keys::common::DELETE))
                        .on_click(cx.listener(move |h, _, _, cx| h.remove_fact(fid.clone(), cx))),
                    ),
            );
        }
        body = body.child(
            tab_through(
                div(),
                [
                    self.fact_key.focus_handle(cx),
                    self.fact_value.focus_handle(cx),
                ],
            )
            .mt(px(rail.item_gap))
            .flex()
            .flex_row()
            // A long 「添加」 goes under the fields: what is typed is seen.
            .flex_wrap()
            .items_center()
            .gap(px(rail.card_pad_y))
            .child(div().w(px(120.0)).flex_none().child(self.fact_key.clone()))
            .child(
                div()
                    .debug_selector(|| "v3-home-fact-value-box".into())
                    .flex_1()
                    .min_w(px(120.0))
                    .child(self.fact_value.clone()),
            )
            .child(
                Button::new("v3-home-fact-add", t(cx, keys::shell_ui::ADD_FACT))
                    .text()
                    .small()
                    .on_click(cx.listener(|h, _, _, cx| h.add_fact(cx))),
            ),
        );
        desk::module(
            "v3-home-facts",
            t(cx, keys::shell_ui::PROJECT_FACTS),
            None,
            body,
            theme,
        )
        .into_any_element()
    }
}

impl Render for Home {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let book = self
            .ws
            .upgrade()
            .map(|ws| ws.read(cx).book.clone())
            .unwrap_or_default();
        self.sync_book(&book, cx);
        let phone = dr_ui::touch::is_phone(cx);
        // PT3's new project: its title takes the caret, selected, on the
        // first frame Home shows it (also when it shows it already). Not on
        // a phone, whose keyboard would cover the page.
        if !book.id.is_empty()
            && self.inline.synced_book_id == book.id
            && crate::take_pending_title_focus(&book.id, cx)
            && !phone
        {
            let field = self.inline.title.clone();
            window.defer(cx, move |window, cx| {
                window.focus(&field.focus_handle(cx), cx);
                field.update(cx, |f, cx| f.select_all_text(cx));
            });
        }
        if book.v3().is_some()
            && (self.source.as_ref().is_none_or(|s| !Rc::ptr_eq(s, &book))
                || (self.stale && self.task.is_none()))
        {
            self.reload(book.clone(), cx);
        }
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let s = theme.scale;
        let locale = Settings::locale(cx);
        let shown = self.shown(&book);
        if phone {
            return self
                .render_phone(&book, shown, window, cx)
                .into_any_element();
        }
        let Shown {
            has_book,
            word_target: effective_word_target,
            daily_target: effective_daily_target,
        } = shown;
        let book_words_count = self
            .loaded
            .as_ref()
            .and_then(|s| s.book_words(LiveWords::read(cx)))
            .map(|m| m.words);
        // The title field is named for the project; without a name, as the
        // placeholder it shows (an entry's title shows only that).
        let title_label: SharedString = match book.name.trim() {
            "" => t(cx, keys::common::UNTITLED),
            name => name.to_owned().into(),
        };
        let synopsis_placeholder = t(cx, keys::chapter_editor::SYNOPSIS_PLACEHOLDER);
        // A template's working copy has no word lines at the top.
        let word_lines = has_book && !self.inline.template_copy;
        let title_failed = self.failed_line(crate::Field::Title, window, cx);
        let synopsis_failed = self.failed_line(crate::Field::Synopsis, window, cx);

        let page = theme.density.page();
        // The head, on the desk: the name, the synopsis, three numbers.
        let mut head = div()
            .debug_selector(|| "v3-home-head".into())
            .w_full()
            .flex()
            .flex_col()
            .gap(px(page.card_gap - 4.0))
            .child(
                div()
                    .id("v3-home-title-input")
                    .debug_selector(|| "v3-home-title-input".into())
                    .role(gpui::Role::TextInput)
                    .aria_label(title_label)
                    .font_role(Role::Prose)
                    .type_px(s.title + 14.0, s.line_title + 18.0)
                    .text_color(p.ink(1).solid())
                    .child(self.inline.title.clone()),
            )
            .children(title_failed)
            .child(
                div()
                    .id("v3-home-synopsis-input")
                    .debug_selector(|| "v3-home-synopsis-input".into())
                    .role(gpui::Role::TextInput)
                    .aria_label(synopsis_placeholder)
                    .max_w(px(640.0))
                    .font_role(Role::Ui)
                    .type_px(s.body, s.line_body + 4.0)
                    .text_color(p.ink(2).solid())
                    .child(self.inline.synopsis.clone()),
            )
            .children(synopsis_failed);
        if !self.error && word_lines {
            head = head.child(self.numbers(
                &book,
                book_words_count,
                effective_word_target,
                effective_daily_target,
                locale,
                &theme,
                cx,
            ));
        }
        if self.error {
            let home = cx.weak_entity();
            head = head.child(div().mt(px(10.0)).child(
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
        }

        // The slips: 继续写 and the Agent's cards on the left, 全书 and
        // 作品设定 on the right, 项目模板 across both.
        let mut left = Vec::new();
        let mut right = Vec::new();
        if let Some(loaded) = &self.loaded {
            let pages = self.pages(&book, loaded);
            if !pages.is_empty() {
                left.push(self.continue_module(&book, pages, has_book, &theme, cx));
            }
        }
        // HC: the Agent's suggestion cards, below 继续写 (`agent_cards.rs`).
        if let Some(cards) = self.agent_cards(window, cx) {
            left.push(cards);
        }
        if book.v3().is_some() {
            right.push(self.book_module(&book, &theme, cx));
        }
        if !self.inline.template_copy && !book.id.is_empty() {
            right.push(self.facts_module(&theme, cx));
        }
        let template = self.render_project_template_block(&book, has_book, window, cx);
        let (gutter, stacked) = self.room(cx);
        let column = div()
            .w_full()
            .pt(px(page.page_inset + 24.0))
            .px(px(gutter))
            .pb(px(page.page_inset + 80.0))
            .flex()
            .flex_col()
            .gap(px(desk::head_gap(&theme)))
            .child(head)
            .child(desk::columns(stacked, left, right, Some(template), &theme));

        // How wide Home is, for the next frame: crossing into a narrower
        // or wider room draws Home again at once.
        let width = self.width.clone();
        let page_width = EditorLook::read(cx).page_width;
        let home = cx.entity_id();
        let probe = canvas(
            move |bounds, _, cx| {
                let w = f32::from(bounds.size.width);
                if (w - width.get()).abs() > 0.25 {
                    width.set(w);
                    if desk::room(w, page_width) != (gutter, stacked) {
                        cx.notify(home);
                    }
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        scroll_y("project-home-v3")
            .debug_selector(|| "project-home-v3".into())
            .relative()
            .size_full()
            .track_scroll(&self.scroll)
            .child(probe)
            .child(glass::surface(Ground::flat(p.desk), column))
            .into_any_element()
    }
}
