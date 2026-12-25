//! The search panel (components.md 「全局搜索与查找条」): a flat floating
//! sheet with the menus' shell; a single-line field with the brush's search
//! icon and the count at its end in index type; group headers are the
//! owner's sand mark and name, the count and kind in index type; every
//! header and hit is a menu row; the row the keyboard is on is the still
//! selected ring; the matched characters are deeper and heavier, never
//! filled.

use std::rc::Rc;
use std::time::Duration;

use dr_i18n::{I18n, Key, Locale, Platform, keys};
use dr_ui::{
    Theme,
    components::{
        Align, IconButton, Layer, PanelIconButton, Place, float, menu::float_shadow,
        menu::slab_edge,
    },
    fonts::{Role, weight},
    glass::{self, Ground, Kind as GlassKind, Mode, Spec, Tone},
    input::{FieldEvent, TextField},
    sand::{self, Icon, KindMark},
    style::DrStyled,
    tokens::{Rgb, menu as m, radius},
    touch,
};
use dr_workspace::{Workspace, WsEvent};
use futures::StreamExt as _;
use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, ElementId, Entity, EventEmitter,
    FocusHandle, Focusable, HighlightStyle, InteractiveElement, IntoElement, ParentElement, Render,
    ScrollStrategy, SharedString, StatefulInteractiveElement, Styled, StyledText, Subscription,
    Task, UniformListScrollHandle, Window, div, point, prelude::FluentBuilder as _, px, size,
    uniform_list,
};

use crate::model::{self, Field, Line};

#[cfg(test)]
#[path = "panel_tests.rs"]
mod tests;

/// The panel's key context.
pub const KEY_CONTEXT: &str = "DrSearch";

gpui::actions!(
    search,
    [
        /// The hit above the selected one.
        SelectPrevious,
        /// The hit below the selected one.
        SelectNext,
    ]
);

/// The panel's keys: ↑ and ↓ move through the hits while its field has the
/// keyboard. The shell binds them (`keymap::add_bindings`).
pub fn key_bindings() -> Vec<gpui::KeyBinding> {
    let c = Some(KEY_CONTEXT);
    vec![
        gpui::KeyBinding::new("up", SelectPrevious, c),
        gpui::KeyBinding::new("down", SelectNext, c),
    ]
}

/// The most hits one search reads (the count reads `N+` past it).
pub const LIMIT: usize = 500;
/// How long typing pauses before a search runs.
pub const DEBOUNCE: Duration = Duration::from_millis(90);
/// The sheet's width.
pub const WIDTH: f32 = 600.0;

/// What the panel asks of whoever shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SearchEvent {
    JumpV3(crate::v3::Jump),
    Close,
}

pub struct SearchPanel {
    lib: Option<Workspace>,
    book: String,
    field: Entity<TextField>,
    query: String,
    v3: Option<V3State>,
    lines: Rc<Vec<Line>>,
    hits: usize,
    /// The line the keyboard is on (a hit).
    selected: Option<usize>,
    searched: bool,
    i18n: I18n,
    scroll: UniformListScrollHandle,
    search: Option<Task<()>>,
    request: u64,
    _subscriptions: Vec<Subscription>,
}

struct V3State {
    /// The query that produced the displayed groups, not a pending query.
    query: String,
    /// First arrival selects a default; losing all prior hits must not make
    /// a later background result look like a first arrival again.
    had_results: bool,
    groups: Rc<Vec<crate::v3::Group>>,
    marks: crate::v3::Marks,
    _subscription: Option<dr_workspace::Subscription>,
    _events: Task<()>,
}

struct DisplayGroup {
    title: String,
    rows: Vec<model::Row>,
    mark: (sand::Kind, Option<Rgb>),
    kind: SharedString,
    fields: Vec<SharedString>,
}

impl EventEmitter<SearchEvent> for SearchPanel {}

impl Focusable for SearchPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.focus_handle(cx)
    }
}

impl SearchPanel {
    fn new(
        lib: Option<Workspace>,
        book: String,
        locale: Locale,
        platform: Platform,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SearchPanel {
        let i18n = I18n::new(locale, platform);
        let placeholder: SharedString = i18n.t(keys::shell_ui::SEARCH_PLACEHOLDER).into();
        let field = cx.new(|cx| {
            TextField::new("search-field", window, cx)
                .icon(Icon::Search)
                .placeholder(placeholder)
        });
        let sub = cx.subscribe(&field, |panel, _, event, cx| match event {
            FieldEvent::Changed(text) => panel.query_changed(text.clone(), cx),
            FieldEvent::Submitted(_) => panel.choose_selected(cx),
            FieldEvent::Cancelled => cx.emit(SearchEvent::Close),
            FieldEvent::Blurred => {}
        });
        SearchPanel {
            lib,
            book,
            field,
            query: String::new(),
            v3: None,
            lines: Rc::default(),
            hits: 0,
            selected: None,
            searched: false,
            i18n,
            scroll: UniformListScrollHandle::new(),
            search: None,
            request: 0,
            _subscriptions: vec![sub],
        }
    }

    /// Version-specific host entry point. The shell handles JumpV3 directly
    /// with Target::Entry { id, module } and open_at for its optional line.
    pub fn new_v3(
        lib: Option<Workspace>,
        book: String,
        marks: crate::v3::Marks,
        locale: Locale,
        platform: Platform,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut panel = Self::new(lib, book, locale, platform, window, cx);
        let (tx, mut rx) = futures::channel::mpsc::unbounded();
        let watched_book = panel.book.clone();
        let subscription = panel.lib.as_ref().map(|lib| {
            lib.subscribe(move |event| {
                // This callback can run on a document holder. Only enqueue;
                // do not read documents or run a query on the publisher.
                // What is searched of the book document is its content; a
                // writing day or a saved checkpoint changes no result,
                // neither as a book event nor through the book document's
                // own (always empty) index row.
                if matches!(event, WsEvent::Local(c) if dr_workspace::is_text_index(c))
                    || matches!(event, WsEvent::Book(b) if b.book.as_str() == watched_book)
                {
                    let _ = tx.unbounded_send(event.clone());
                }
            })
        });
        // The panel's own field is its one strong handle on the library, so
        // the library goes with the panel. Its tasks hold a weak one: a task
        // the panel's drop cancels keeps what it captured until its executor
        // next runs it, and a library swap closing the library right then
        // would find it still held (`dr_shell::library::replace`).
        let lib = panel.lib.as_ref().map(Workspace::downgrade);
        let book = panel.book.clone();
        let events = cx.spawn(async move |this, cx| {
            while let Some(first) = rx.next().await {
                let mut batch = vec![first];
                while let Ok(event) = rx.try_recv() {
                    batch.push(event);
                }
                if !this
                    .read_with(cx, |p, _| !p.query.is_empty())
                    .unwrap_or(false)
                {
                    continue;
                }
                let Some(lib) = lib.clone() else { break };
                let book = book.clone();
                let relevant = cx
                    .background_executor()
                    .spawn(async move {
                        let Some(lib) = lib.upgrade() else {
                            return false;
                        };
                        batch.iter().any(|event| match event {
                            WsEvent::Book(b) => b.book.as_str() == book,
                            WsEvent::Local(c) if c.table == "index" => lib
                                .library()
                                .doc_info(&c.key)
                                .ok()
                                .flatten()
                                .is_some_and(|d| d.book_id.as_deref() == Some(book.as_str())),
                            _ => false,
                        })
                    })
                    .await;
                if relevant {
                    let _ = this.update(cx, |panel, cx| {
                        // Read the current query now, not the text that was
                        // current when the index event arrived.
                        panel.run_query(panel.query.clone(), Duration::ZERO, cx);
                    });
                }
            }
        });
        panel.v3 = Some(V3State {
            groups: Rc::default(),
            marks,
            query: String::new(),
            had_results: false,
            _subscription: subscription,
            _events: events,
        });
        panel
    }

    pub fn v3_groups(&self) -> Option<&[crate::v3::Group]> {
        self.v3.as_ref().map(|s| s.groups.as_slice())
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.field.focus_handle(cx).focus(window, cx);
    }

    /// The language changed while the panel is open.
    pub fn set_locale(&mut self, locale: Locale, platform: Platform) {
        if self.i18n.locale() != locale || self.i18n.platform() != platform {
            self.i18n = I18n::new(locale, platform);
        }
    }

    /// The line the keyboard is on.
    pub fn selected(&self) -> Option<Line> {
        self.selected.and_then(|i| self.lines.get(i).copied())
    }

    /// Types `text` into the field and searches at once (tests, captures,
    /// a query carried over from elsewhere).
    pub fn set_query(&mut self, text: &str, cx: &mut Context<Self>) {
        self.field.update(cx, |f, cx| f.set_text(text, cx));
        self.run_query(text.to_owned(), Duration::ZERO, cx);
    }

    /// Whether a search is waiting or running.
    pub fn is_searching(&self) -> bool {
        self.search.is_some()
    }

    fn query_changed(&mut self, text: String, cx: &mut Context<Self>) {
        self.run_query(text, DEBOUNCE, cx);
    }

    fn run_query(&mut self, text: String, wait: Duration, cx: &mut Context<Self>) {
        self.request += 1;
        let request = self.request;
        self.query = text.trim().to_owned();
        if self.query.is_empty() {
            self.search = None;

            self.set_v3_results(Vec::new(), false, cx);

            return;
        }
        // Weak, as the event task's (see `new_v3`).
        let (Some(lib), book, query) = (
            self.lib.as_ref().map(Workspace::downgrade),
            self.book.clone(),
            self.query.clone(),
        ) else {
            return;
        };
        // A newer search drops the one still waiting or running.
        self.search = Some(cx.spawn(async move |this, cx| {
            if !wait.is_zero() {
                cx.background_executor().timer(wait).await;
            }
            let asked = query.clone();
            let asked_book = book.clone();
            let hits = cx
                .background_executor()
                .spawn(async move {
                    // Gone only with the panel, which reads no result then.
                    let Some(lib) = lib.upgrade() else {
                        return Ok(Vec::new());
                    };
                    crate::v3::search(&lib, &book, &query, LIMIT)
                })
                .await;
            this.update(cx, |panel, cx| {
                // Equal text is insufficient for A → B → A or a requery
                // after indexing. Each panel is bound to one library/book;
                // replacing it also drops its subscription and task.
                if panel.request != request || panel.query != asked || panel.book != asked_book {
                    return;
                }
                panel.search = None;
                match hits {
                    Ok(groups) => panel.set_v3_results(groups, true, cx),
                    Err(error) => {
                        log::warn!("search failed: {error}");

                        panel.set_v3_results(Vec::new(), false, cx);
                    }
                }
            })
            .ok();
        }));
    }

    fn set_v3_results(
        &mut self,
        groups: Vec<crate::v3::Group>,
        searched: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = &mut self.v3 else {
            return;
        };
        let same_query = state.query == self.query;
        if same_query && state.groups.as_slice() == groups.as_slice() {
            // An unrelated index update must not change where Enter goes or
            // schedule a scroll on the next frame.
            self.searched = searched;
            cx.notify();
            return;
        }
        let previous = self.selected.and_then(|i| match self.lines.get(i) {
            Some(Line::Hit(g, r)) if same_query => {
                Some((&state.groups[*g].target, &state.groups[*g].rows[*r]))
            }
            _ => None,
        });
        let first_results = !same_query || !state.had_results;
        self.hits = groups.iter().map(|g| g.rows.len()).sum();
        // Visually merge consecutive groups belonging to the same Entry so the
        // list never shows duplicate entry headers for title + module hits,
        // while preserving each hit's exact `(g, r)` target for navigation.
        let mut lines = Vec::new();
        let mut last_entry: Option<&str> = None;
        for (g, group) in groups.iter().enumerate() {
            let entry_id = match &group.target {
                crate::v3::Target::Entry { id, .. } => Some(id.as_str()),
                crate::v3::Target::Material(_) => None,
            };
            let same_as_prev = entry_id.is_some() && entry_id == last_entry;
            if !same_as_prev {
                lines.push(Line::Header(g));
            }
            last_entry = entry_id;
            lines.extend((0..group.rows.len()).map(|r| Line::Hit(g, r)));
        }
        self.selected = if first_results {
            lines.iter().position(|l| matches!(l, Line::Hit(..)))
        } else {
            // Row equality includes field, paragraph, snippet and match
            // range, plus the exact entry/module or material target. If a
            // changed result no longer identifies one unique hit, require
            // an explicit arrow/click instead of choosing another target.
            let mut matches = lines.iter().enumerate().filter_map(|(i, line)| {
                let Line::Hit(g, r) = *line else { return None };
                (previous == Some((&groups[g].target, &groups[g].rows[r]))).then_some(i)
            });
            let first = matches.next();
            first.filter(|_| matches.next().is_none())
        };
        self.lines = Rc::new(lines);
        let meta = (self.hits > 0).then(|| {
            SharedString::from(self.i18n.fmt(
                keys::global_search::STATS,
                &[
                    ("groups", &groups.len()),
                    (
                        "occurrences",
                        &if self.hits >= LIMIT {
                            format!("{LIMIT}+")
                        } else {
                            self.hits.to_string()
                        },
                    ),
                ],
            ))
        });
        state.had_results = (same_query && state.had_results) || !groups.is_empty();
        state.groups = Rc::new(groups);
        state.query = self.query.clone();
        self.searched = searched;
        self.field.update(cx, |f, cx| f.set_meta(meta, cx));
        if first_results {
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        } else if let Some(selected) = self.selected {
            self.scroll
                .scroll_to_item(selected, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let hits: Vec<usize> = (0..self.lines.len())
            .filter(|i| matches!(self.lines[*i], Line::Hit(..)))
            .collect();
        if hits.is_empty() {
            return;
        }
        let next = match self
            .selected
            .and_then(|s| hits.iter().position(|h| *h == s))
        {
            Some(at) => (at as isize + by).rem_euclid(hits.len() as isize) as usize,
            None if by < 0 => hits.len() - 1,
            None => 0,
        };
        self.selected = Some(hits[next]);
        self.scroll
            .scroll_to_item(hits[next], ScrollStrategy::Nearest);
        cx.notify();
    }

    fn choose_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(i) = self.selected {
            self.choose(i, cx);
        }
    }

    fn choose(&mut self, line: usize, cx: &mut Context<Self>) {
        if let Some(state) = &self.v3 {
            let jump = match self.lines.get(line) {
                Some(Line::Header(g)) => crate::v3::jump(&state.groups[*g], None),
                Some(Line::Hit(g, r)) => {
                    crate::v3::jump(&state.groups[*g], state.groups[*g].rows.get(*r))
                }
                None => return,
            };
            cx.emit(SearchEvent::JumpV3(jump));
        }
    }
}

fn field_label(field: Field) -> Key {
    use keys::global_search::field as search_field;
    match field {
        Field::Title => search_field::TITLE,
        Field::Summary => keys::project_picker::desk::form::SUMMARY_LABEL,
        Field::Body => search_field::BODY,
        Field::Description => keys::relation_types::DESCRIPTION,
        Field::Patch => keys::references_panel::kind::PATCH,
    }
}

/// Byte range of the first case-folded match of `query` in `text`.
fn find(text: &str, query: &str) -> Option<std::ops::Range<usize>> {
    let hay: Vec<char> = text.chars().collect();
    let needle: Vec<char> = query.chars().collect();
    if needle.is_empty() || needle.len() > hay.len() {
        return None;
    }
    let fold = |c: char| c.to_lowercase().next().unwrap_or(c);
    let at = (0..=hay.len() - needle.len()).find(|&i| {
        hay[i..i + needle.len()]
            .iter()
            .zip(&needle)
            .all(|(a, b)| fold(*a) == fold(*b))
    })?;
    Some(model::char_range(text, at, needle.len()))
}

impl Render for SearchPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let s = theme.scale;
        let viewport = window.viewport_size();
        let phone = touch::is_phone(cx);
        let row_h = s.menu_row.max(s.line_body + 2.0 * m::ROW_PAD_Y);
        let max_list = (f32::from(viewport.height) * 0.62).max(row_h * 4.0);
        let list_h = (self.lines.len() as f32 * row_h).min(max_list);
        let hit_style = HighlightStyle {
            font_weight: Some(weight::SEMIBOLD),
            color: Some(p.ink(1).solid()),
            ..Default::default()
        };

        let entity = cx.entity();
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .px(px(12.0))
            .pt(px(12.0))
            .pb(px(8.0))
            .child(div().flex_1().min_w_0().child(self.field.clone()))
            .child(
                PanelIconButton::new("search-close", Icon::Close)
                    .label(self.i18n.t(keys::global_search::CLOSE_TITLE))
                    .on_click({
                        let entity = entity.clone();
                        move |_, _, cx| entity.update(cx, |_, cx| cx.emit(SearchEvent::Close))
                    }),
            );

        let groups: Vec<DisplayGroup> = if let Some(state) = &self.v3 {
            let mut merged_counts: Vec<usize> = state.groups.iter().map(|g| g.rows.len()).collect();
            let mut idx = 0;
            while idx < state.groups.len() {
                if let crate::v3::Target::Entry { id, .. } = &state.groups[idx].target {
                    let mut total = state.groups[idx].rows.len();
                    let mut j = idx + 1;
                    while j < state.groups.len() {
                        if matches!(&state.groups[j].target, crate::v3::Target::Entry { id: next_id, .. } if next_id == id)
                        {
                            total += state.groups[j].rows.len();
                            j += 1;
                        } else {
                            break;
                        }
                    }
                    merged_counts[idx] = total;
                    idx = j;
                } else {
                    idx += 1;
                }
            }
            state
                .groups
                .iter()
                .enumerate()
                .map(|(i, g)| {
                    let count_kind: SharedString = match &g.module_name {
                        Some(m) if !m.is_empty() => format!("{}  {m}", merged_counts[i]).into(),
                        _ => format!("{}", merged_counts[i]).into(),
                    };
                    DisplayGroup {
                        title: g.title.clone(),
                        rows: g.rows.clone(),
                        mark: (state.marks)(&g.target),
                        kind: count_kind,
                        fields: g
                            .rows
                            .iter()
                            .map(|r| {
                                if r.field != Field::Title
                                    && let Some(m) = g.module_name.as_deref()
                                    && !m.is_empty()
                                {
                                    SharedString::from(m.to_owned())
                                } else {
                                    self.i18n.t(field_label(r.field)).into()
                                }
                            })
                            .collect(),
                    }
                })
                .collect()
        } else {
            Vec::new()
        };
        let lines = self.lines.clone();
        let selected = self.selected;
        let query = self.query.clone();
        let kinds: Vec<SharedString> = groups.iter().map(|g| g.kind.clone()).collect();
        let fields: Vec<Vec<SharedString>> = groups.iter().map(|g| g.fields.clone()).collect();
        let list_entity = entity.clone();
        let list = uniform_list("search-results", lines.len(), move |range, window, cx| {
            range
                .map(|i| {
                    let line = lines[i];
                    let current = selected == Some(i);
                    let id = ElementId::Name(format!("search-line-{i}").into());
                    let row = glass::glass_box(
                        id,
                        GlassKind::Hidden,
                        Mode::default(),
                        current,
                        Spec::new(Tone::Clear, radius::MENU_ROW).rim(3.0),
                        window,
                        cx,
                    )
                    .debug_selector(move || format!("search-line-{i}"))
                    .w_full()
                    .h(px(row_h))
                    .px(px(m::ROW_PAD_X))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(m::ICON_GAP))
                    .cursor_pointer()
                    .font_role(Role::Ui)
                    .type_px(s.menu_text, s.menu_line);
                    let entity = list_entity.clone();
                    let hover_entity = list_entity.clone();
                    let row = row.on_click(move |_, _, cx| {
                        entity.update(cx, |panel, cx| panel.choose(i, cx))
                    });
                    let row = match line {
                        Line::Header(g) => {
                            let group = &groups[g];
                            let (kind, color) = group.mark;
                            let mut mark = KindMark::new(
                                ElementId::Name(format!("search-mark-{i}").into()),
                                kind,
                            )
                            .scale(m::ICON / sand::MARK_SLOT);
                            if let Some(c) = color {
                                mark = mark.color(c);
                            }
                            let title: SharedString = group.title.clone().into();
                            let lit: Vec<_> = find(&title, &query)
                                .map(|r| (r, hit_style))
                                .into_iter()
                                .collect();
                            row.text_color(p.ink(2).solid())
                                .child(mark)
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .weight(weight::MEDIUM)
                                        .child(StyledText::new(title).with_highlights(lit)),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .font_role(Role::Index)
                                        .type_px(s.caption, s.line_caption)
                                        .text_color(p.ink(3).solid())
                                        .child(kinds[g].clone()),
                                )
                        }
                        Line::Hit(g, r) => {
                            let hit = &groups[g].rows[r];
                            let text: SharedString = hit.snippet.clone().into();
                            let lit = if hit.highlight.is_empty() {
                                Vec::new()
                            } else {
                                vec![(hit.highlight.clone(), hit_style)]
                            };
                            row.text_color(p.ink(2).solid())
                                .child(div().flex_none().w(px(m::ICON)).h(px(1.0)))
                                .child(
                                    div()
                                        .flex_none()
                                        .w(px(48.0))
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .font_role(Role::Index)
                                        .type_px(s.caption, s.line_caption)
                                        .text_color(p.ink(3).solid())
                                        .child(fields[g][r].clone()),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(StyledText::new(text).with_highlights(lit)),
                                )
                        }
                    };
                    div()
                        .id(ElementId::Name(format!("search-row-wrap-{i}").into()))
                        .w_full()
                        .px(px(m::ROW_INSET))
                        .on_hover(move |on, _, cx| {
                            if *on && matches!(line, Line::Hit(..)) {
                                hover_entity.update(cx, |panel, cx| {
                                    if panel.selected != Some(i) {
                                        panel.selected = Some(i);
                                        cx.notify();
                                    }
                                });
                            }
                        })
                        .child(row)
                })
                .collect::<Vec<_>>()
        })
        .track_scroll(&self.scroll)
        .w_full()
        .map(|list| {
            if phone {
                list.h_full()
            } else {
                list.h(px(list_h))
            }
        });

        let body = if phone && !self.lines.is_empty() {
            div().size_full().child(list).into_any_element()
        } else if phone && self.query.is_empty() {
            div().into_any_element()
        } else if !self.lines.is_empty() {
            div().pb(px(m::PAD_Y)).child(list).into_any_element()
        } else if self.searched && !self.query.is_empty() {
            div()
                .px(px(m::ROW_INSET + m::ROW_PAD_X))
                .pb(px(14.0))
                .font_role(Role::Ui)
                .type_px(s.secondary, s.line_body)
                .text_color(p.muted().solid())
                .child(self.i18n.t(keys::global_search::NO_RESULTS))
                .into_any_element()
        } else if self.query.is_empty() {
            div()
                .px(px(m::ROW_INSET + m::ROW_PAD_X))
                .pb(px(12.0))
                .font_role(Role::Index)
                .type_px(s.caption, s.line_caption)
                .text_color(p.muted().solid())
                .child(self.i18n.t(keys::shell_ui::SEARCH_HINT))
                .into_any_element()
        } else {
            div().into_any_element()
        };

        if phone {
            return self.page(body, &theme, cx);
        }

        let close = entity.clone();
        let sheet = div()
            .id("search-panel")
            .key_context(KEY_CONTEXT)
            .occlude()
            .relative()
            .w(px(WIDTH.min(f32::from(viewport.width) - 32.0)))
            .rounded(px(radius::SHEET))
            .bg(p.desk.solid())
            .shadow(float_shadow(p))
            .child(slab_edge(p, radius::SHEET))
            // The arrows move through the hits while the field has focus
            // ([`key_bindings`]; the shell keeps them in its keymap).
            .on_action(cx.listener(|panel, _: &SelectPrevious, _, cx| panel.step(-1, cx)))
            .on_action(cx.listener(|panel, _: &SelectNext, _, cx| panel.step(1, cx)))
            .on_mouse_down_out(move |_, _, cx| {
                close.update(cx, |_, cx| cx.emit(SearchEvent::Close))
            })
            .child(header)
            .child(body);
        // Centred near the top, like the 0.1 client's search: below a band
        // a seventh of the window high.
        let band = Bounds {
            origin: point(px(0.0), px(0.0)),
            size: size(viewport.width, viewport.height * 0.14),
        };
        float(
            Place::Rect {
                rect: band,
                align: Align::Center,
                gap: 0.0,
            },
            Layer::Dialog,
            glass::surface(Ground::flat(p.desk), sheet),
        )
        .into_any_element()
    }
}

impl SearchPanel {
    /// On a phone the search is a page of its own: what was found above, and
    /// the field at the foot, over the keyboard.
    fn page(&self, body: AnyElement, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let p = theme.palette;
        let entity = cx.entity();
        let clear = entity.clone();
        let sheet = div()
            .id("search-panel")
            .debug_selector(|| "search-page".into())
            .key_context(KEY_CONTEXT)
            .absolute()
            .inset_0()
            .occlude()
            .bg(p.desk.solid())
            .on_action(cx.listener(|panel, _: &SelectPrevious, _, cx| panel.step(-1, cx)))
            .on_action(cx.listener(|panel, _: &SelectNext, _, cx| panel.step(1, cx)))
            .pt(px(touch::head(cx)))
            .pb(px(touch::edge(cx) + 8.0))
            .flex()
            .flex_col()
            .child(
                div()
                    .relative()
                    .flex_none()
                    .px(px(12.0))
                    .pb(px(8.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div().debug_selector(|| "search-back".into()).child(
                            IconButton::new("search-back", Icon::ArrowBack)
                                .label(self.i18n.t(keys::shell_ui::BACK_PLAIN))
                                .on_click(move |_, _, cx| {
                                    entity.update(cx, |_, cx| cx.emit(SearchEvent::Close))
                                }),
                        ),
                    )
                    .child(
                        div()
                            .font_role(Role::Structure)
                            .weight(weight::BOLD)
                            .type_px(20.0, 28.0)
                            .text_color(p.ink(1).solid())
                            .child(self.i18n.t(keys::phone::SEARCH)),
                    )
                    .child(touch::fixed()),
            )
            .child(div().flex_1().min_h_0().child(body))
            .child(
                div()
                    .relative()
                    .flex_none()
                    .px(px(12.0))
                    .pt(px(8.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().flex_1().min_w_0().child(self.field.clone()))
                    .when(!self.query.is_empty(), |el| {
                        el.child(
                            IconButton::new("search-clear", Icon::Close)
                                .label(self.i18n.t(keys::notifications::CLEAR))
                                .on_click(move |_, _, cx| {
                                    clear.update(cx, |panel, cx| panel.set_query("", cx))
                                }),
                        )
                    })
                    .child(touch::fixed()),
            );
        glass::surface(Ground::flat(p.desk), sheet).into_any_element()
    }
}
