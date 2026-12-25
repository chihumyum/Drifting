//! The structure on a phone: a page with a two-way switch, the levels as an
//! indented list and the templates by where their entries live; a level's
//! settings as a page of its own. The data, the counts and every write are
//! the desktop's (`template_structure.rs`, `v3/page.rs`).

use std::{collections::BTreeMap, rc::Rc};

use dr_i18n::keys::{self, template_editor as k5, v3_levels as levels, v3_shell, v5_fill};
use dr_ui::{
    Theme,
    components::{Segmented, menu::RowIcon},
    fonts::Role,
    sand::{self, Icon, KindMark},
    style::DrStyled as _,
    tokens::Rgb,
    touch,
};
use gpui::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};
use serde_json::{Value, json};

use super::{Graph, below_summary, level_rows};
use crate::{
    book::{Book, v3::BookV3},
    pages::{PageViewHost, RunRow},
    strings::{t, tf, tp},
    v3::{
        self, entry_target,
        page::{display_name, set_auto_link, set_override, toggle_level},
        touch_form::{self as form, Choice, Row},
    },
    workspace::over::Over,
};

const ROW_H: f32 = 50.0;
/// How far one level stands in from the one it lives in.
const STEP: f32 = 18.0;

/// 层级｜模板, and what each lists.
pub struct StructurePage {
    host: PageViewHost,
    back: RunRow,
    templates: bool,
}

/// One line of the structure.
struct Line {
    selector: SharedString,
    open: Over,
    mark: (sand::Kind, Option<Rgb>),
    name: SharedString,
    note: SharedString,
    depth: usize,
    level: bool,
    accept: bool,
    link: bool,
}

impl StructurePage {
    pub fn new(host: PageViewHost, back: RunRow) -> Self {
        Self {
            host,
            back,
            templates: false,
        }
    }

    pub fn refresh(&mut self, book: Rc<Book>, cx: &mut Context<Self>) {
        self.host.book = book;
        cx.notify();
    }

    fn line(&self, line: Line, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let Line {
            selector,
            open,
            mark: (kind, color),
            name,
            note,
            depth,
            level,
            accept,
            link,
        } = line;
        let ws = self.host.workspace.clone();
        let press: crate::pages::RunRow = Rc::new(move |_, cx| {
            ws.update(cx, |ws, cx| ws.lay_over(open.clone(), cx)).ok();
        });
        let signs = [
            (level, Icon::Layers),
            (accept, Icon::ArrowIn),
            (link, Icon::KnotLinks),
        ];
        let debug = selector.clone();
        form::pressed(selector.clone(), Some(press), window, cx)
            .debug_selector(move || debug.to_string())
            .role(gpui::Role::Button)
            .aria_label(name.clone())
            .min_h(px(ROW_H))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(9.0))
            .child(
                div().flex_none().ml(px(STEP * depth as f32)).child(
                    KindMark::new(SharedString::from(format!("{selector}-mark")), kind)
                        .when_some(color, |mark, color| mark.color(color)),
                ),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .type_px(s.body, s.line_body)
                    .text_color(p.ink(1).solid())
                    .child(name),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.ink(4).solid())
                    .child(note),
            )
            .children(
                signs
                    .into_iter()
                    .filter(|(on, _)| *on)
                    .map(|(_, icon)| sand::icon(icon, 16.0, p.ink(3).solid())),
            )
            .into_any_element()
    }

    /// The levels, a card for each that lives outermost.
    fn levels(&self, v: &BookV3, cx: &App) -> Vec<Vec<Line>> {
        let book = &self.host.book;
        let mut cards: Vec<Vec<Line>> = Vec::new();
        for (id, depth) in level_rows(v) {
            let Some((entry, level)) = v.entry(&id).zip(v.levels.get(&id)) else {
                continue;
            };
            let line = Line {
                selector: format!("phone-structure-level-{id}").into(),
                mark: entry_target(&id).map_or((sand::Kind::Element, None), |to| book.mark(&to)),
                name: entry.title.clone().into(),
                note: below_summary(v, &id, cx).unwrap_or_default(),
                open: Over::Level(id),
                depth,
                level: entry.level,
                accept: level.settings.accept,
                link: level.settings.auto_link,
            };
            match cards.last_mut() {
                Some(card) if depth > 0 => card.push(line),
                _ => cards.push(vec![line]),
            }
        }
        cards
    }

    /// The templates, those whose entries mostly live under one outermost
    /// entry together, those no entry uses last.
    fn templates(&self, v: &BookV3, cx: &App) -> Vec<Vec<Line>> {
        let graph = Graph::read(v);
        let places = places(v);
        let mut cards: BTreeMap<usize, Vec<Line>> = BTreeMap::new();
        for template in v.templates.iter().filter(|t| t.deleted_at.is_none()) {
            let used = !graph.unused.contains(&template.id);
            let place = places.get(template.id.as_str()).copied().filter(|_| used);
            let note = match place.and_then(|at| v.entry(&v.roots[at])) {
                Some(root) => root.title.clone().into(),
                None => t(cx, v5_fill::UNUSED_TEMPLATES),
            };
            cards
                .entry(place.unwrap_or(usize::MAX))
                .or_default()
                .push(Line {
                    selector: format!("phone-structure-template-{}", template.id).into(),
                    open: Over::Template(Some(template.id.clone())),
                    mark: (
                        crate::book::v3::mark(template.mark.as_deref(), &template.id),
                        template.color.as_deref().and_then(crate::book::color_of),
                    ),
                    name: template.name.clone().into(),
                    note,
                    depth: 0,
                    level: template.level,
                    accept: template.settings.accept == Some(true),
                    link: template.settings.auto_link == Some(true),
                });
        }
        cards.into_values().collect()
    }
}

/// For each template, which outermost entry (its place among the roots)
/// most of the template's entries live under; the earliest of equals.
fn places(v: &BookV3) -> BTreeMap<&str, usize> {
    let mut counts: BTreeMap<&str, BTreeMap<usize, usize>> = BTreeMap::new();
    for entry in &v.entries {
        let Some(template) = v.template_of(&entry.id) else {
            continue;
        };
        let mut at = entry.id.as_str();
        // A malformed chain ends the walk.
        for _ in 0..v.entries.len() {
            match v.entry(at).and_then(|e| e.parent.as_deref()) {
                Some(parent) => at = parent,
                None => break,
            }
        }
        if let Some(root) = v.roots.iter().position(|root| root == at) {
            *counts
                .entry(template.id.as_str())
                .or_default()
                .entry(root)
                .or_default() += 1;
        }
    }
    counts
        .into_iter()
        .filter_map(|(template, roots)| {
            let most = roots.values().copied().max()?;
            let root = roots.into_iter().find(|(_, n)| *n == most)?.0;
            Some((template, root))
        })
        .collect()
}

impl Render for StructurePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let book = self.host.book.clone();
        let (lines, count) = match book.v3() {
            Some(v) if self.templates => {
                let n = v
                    .templates
                    .iter()
                    .filter(|t| t.deleted_at.is_none())
                    .count();
                let count = tp(cx, v5_fill::STRUCTURE_TEMPLATES, n as u64, &[("count", &n)]);
                (self.templates(v, cx), count)
            }
            Some(v) => {
                let cards = self.levels(v, cx);
                let n: usize = cards.iter().map(Vec::len).sum();
                let count = tp(cx, v5_fill::STRUCTURE_LEVELS, n as u64, &[("count", &n)]);
                (cards, count)
            }
            None => Default::default(),
        };
        let this = cx.entity();
        let top = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                Segmented::new(
                    "phone-structure-face",
                    [
                        t(cx, v3_shell::LEVEL_SWITCH),
                        t(cx, keys::shell_ui::TEMPLATES_PLAIN),
                    ],
                    usize::from(self.templates),
                )
                .keys(["levels", "templates"])
                .on_change(move |index, _, cx| {
                    this.update(cx, |page, cx| {
                        page.templates = index == 1;
                        cx.notify();
                    });
                }),
            )
            .child(
                div()
                    .debug_selector(|| "phone-structure-count".into())
                    .font_role(Role::Index)
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.ink(4).solid())
                    .child(count),
            )
            .into_any_element();
        let mut parts = vec![top];
        for (index, lines) in lines.into_iter().enumerate() {
            let lines: Vec<_> = lines
                .into_iter()
                .map(|line| self.line(line, window, cx))
                .collect();
            parts.push(form::card(
                SharedString::from(format!("phone-structure-card-{index}")),
                lines,
                &theme,
            ));
        }
        let ws = self.host.workspace.clone();
        let new = v3::has_template_creator(cx).then(|| {
            form::foot_button(
                "phone-structure-new-template",
                Icon::Plus,
                t(cx, v3_shell::NEW_TEMPLATE),
                move |_, cx| {
                    ws.update(cx, |ws, cx| ws.lay_over(Over::Template(None), cx))
                        .ok();
                },
                window,
                cx,
            )
        });
        let body = div()
            .relative()
            .size_full()
            .child(form::body(
                "phone-structure-scroll",
                new.is_some(),
                parts,
                cx,
            ))
            .children(new);
        page("phone-structure", t(cx, v5_fill::STRUCTURE), &self.back, cx).render(body, window, cx)
    }
}

fn page(id: &'static str, name: SharedString, back: &RunRow, cx: &App) -> touch::Page {
    let back = back.clone();
    touch::Page::new(id, name, form::back_label(cx), move |window, cx| {
        back(window, cx)
    })
}

/// What is chosen on a level's page.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Setting {
    Template,
    Display,
    Home,
    Shortcuts,
}

impl Setting {
    const ALL: [Setting; 4] = [
        Setting::Template,
        Setting::Display,
        Setting::Home,
        Setting::Shortcuts,
    ];

    fn key(self) -> &'static str {
        match self {
            Setting::Template => "default_template",
            Setting::Display => "display",
            Setting::Home => "home",
            Setting::Shortcuts => "format_shortcuts",
        }
    }

    fn label(self, cx: &App) -> SharedString {
        t(
            cx,
            match self {
                Setting::Template => levels::DEFAULT_TEMPLATE,
                Setting::Display => levels::DISPLAY,
                Setting::Home => levels::HOME,
                Setting::Shortcuts => levels::FORMAT_SHORTCUTS,
            },
        )
    }
}

/// One thing a setting can be.
struct Offer {
    icon: RowIcon,
    label: SharedString,
    value: Value,
}

/// A level's settings (`kernel-v5.md` §16): its two switches and what lives
/// below it starts with, then its template.
pub struct LevelPage {
    host: PageViewHost,
    id: String,
    back: RunRow,
    choosing: Option<Setting>,
}

impl LevelPage {
    pub fn new(host: PageViewHost, id: String, back: RunRow) -> Self {
        Self {
            host,
            id,
            back,
            choosing: None,
        }
    }

    pub fn refresh(&mut self, book: Rc<Book>, cx: &mut Context<Self>) {
        self.host.book = book;
        cx.notify();
    }

    /// What `setting` can be here, and which of them it is.
    fn options(&self, v: &BookV3, setting: Setting, cx: &App) -> (Vec<Offer>, usize) {
        let Some(level) = v.levels.get(&self.id) else {
            return Default::default();
        };
        let now = &level.settings;
        let plain = |icon: Icon, label: SharedString, value: Value| Offer {
            icon: icon.into(),
            label,
            value,
        };
        let (options, value) = match setting {
            Setting::Template => {
                let mut all = vec![plain(Icon::Close, t(cx, levels::NONE), Value::Null)];
                all.extend(
                    v.templates
                        .iter()
                        .filter(|t| t.deleted_at.is_none())
                        .map(|t| Offer {
                            icon: RowIcon::Mark(
                                crate::book::v3::mark(t.mark.as_deref(), &t.id),
                                t.color.as_deref().and_then(crate::book::color_of),
                            ),
                            label: t.name.clone().into(),
                            value: json!(t.id),
                        }),
                );
                (all, json!(now.default_template))
            }
            Setting::Display => (
                [
                    ("list", Icon::ViewList),
                    ("grid", Icon::ViewGrid),
                    ("board", Icon::LanesStagger),
                    ("island", Icon::StonesTriad),
                ]
                .map(|(value, icon)| plain(icon, display_name(value, cx), json!(value)))
                .into(),
                json!(now.display),
            ),
            Setting::Home => {
                let unset = match v.entry(&self.id) {
                    Some(entry) if entry.level => t(cx, levels::THIS_LEVEL),
                    _ => t(cx, v3_shell::OUTERMOST),
                };
                let mut all = vec![plain(Icon::Layers, unset, Value::Null)];
                all.extend(
                    v.entries
                        .iter()
                        .filter(|e| e.level && e.id != self.id)
                        .map(|e| {
                            let (mark, color) = entry_target(&e.id)
                                .map_or((sand::Kind::Element, None), |to| self.host.book.mark(&to));
                            Offer {
                                icon: RowIcon::Mark(mark, color),
                                label: e.title.clone().into(),
                                value: json!(e.id),
                            }
                        }),
                );
                (all, json!(now.home))
            }
            Setting::Shortcuts => (
                [
                    ("full", levels::FORMAT_FULL),
                    ("notes", levels::FORMAT_NOTES),
                    ("plain", levels::FORMAT_PLAIN),
                ]
                .map(|(value, label)| plain(Icon::MovableType, t(cx, label), json!(value)))
                .into(),
                json!(now.format_shortcuts),
            ),
        };
        let at = options.iter().position(|o| o.value == value).unwrap_or(0);
        (options, at)
    }

    /// Whether the level itself sets it, over its template.
    fn overridden(&self, v: &BookV3, setting: Setting) -> bool {
        v.entry(&self.id)
            .and_then(|e| e.overrides.as_ref())
            .is_some_and(|o| match setting {
                Setting::Template => o.default_template.is_some(),
                Setting::Display => o.display.is_some(),
                Setting::Home => o.home.is_some(),
                Setting::Shortcuts => o.format_shortcuts.is_some(),
            })
    }

    fn sheet(
        &self,
        v: &BookV3,
        setting: Setting,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let this = cx.weak_entity();
        let close: touch::Close = Rc::new(move |_, cx| {
            this.update(cx, |page, cx| {
                page.choosing = None;
                cx.notify();
            })
            .ok();
        });
        let write = |value: Option<Value>| {
            let (host, id) = (self.host.clone(), self.id.clone());
            move |_: &mut Window, cx: &mut App| {
                set_override(&host, &id, setting.key(), value.clone(), cx)
            }
        };
        let (options, at) = self.options(v, setting, cx);
        let options = options
            .into_iter()
            .enumerate()
            .map(|(index, o)| Choice::new(o.icon, o.label, index == at, write(Some(o.value))))
            .collect();
        let label = setting.label(cx);
        let restore = self
            .overridden(v, setting)
            .then(|| {
                let words = tf(cx, levels::RESTORE, &[("name", &label)]);
                Choice::new(Icon::Rotate, words, false, write(None))
            })
            .into_iter()
            .collect();
        form::choices(
            "phone-level-choice",
            label,
            options,
            restore,
            close,
            window,
            cx,
        )
    }
}

impl Render for LevelPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let book = self.host.book.clone();
        let Some((v, entry)) = book.v3().and_then(|v| Some((v, v.entry(&self.id)?))) else {
            return div().into_any_element();
        };
        let settings = v.levels.get(&self.id).map(|l| &l.settings);
        let (host, id) = (self.host.clone(), self.id.clone());
        let mut switches = vec![
            Row::new("phone-level-switch", t(cx, v3_shell::LEVEL_SWITCH))
                .note(t(cx, k5::LEVEL_HINT))
                .switch(entry.level, move |window, cx| {
                    toggle_level(host.clone(), id.clone(), window, cx)
                }),
        ];
        let accept = settings.is_some_and(|s| s.accept);
        let (host, id) = (self.host.clone(), self.id.clone());
        switches.push(
            Row::new("phone-level-accept", t(cx, levels::ACCEPT)).switch(accept, move |_, cx| {
                set_override(&host, &id, "accept", Some(json!(!accept)), cx)
            }),
        );
        // What lives below it links by itself: only a level has a below.
        if entry.level {
            let on = settings.is_some_and(|s| s.auto_link);
            let (host, id) = (self.host.clone(), self.id.clone());
            switches.push(
                Row::new("phone-level-autolink", t(cx, levels::AUTO_LINK))
                    .switch(on, move |_, cx| set_auto_link(&host, &id, !on, true, cx)),
            );
        }
        let mut parts = vec![form::rows("phone-level-switches", switches, window, cx)];
        if settings.is_some() {
            let rows: Vec<_> = Setting::ALL
                .into_iter()
                .map(|setting| {
                    let (options, at) = self.options(v, setting, cx);
                    let value = options.get(at).map(|o| o.label.clone()).unwrap_or_default();
                    let this = cx.weak_entity();
                    Row::new(format!("phone-level-{}", setting.key()), setting.label(cx))
                        .value(value)
                        .chooses(move |_, cx| {
                            this.update(cx, |page, cx| {
                                page.choosing = Some(setting);
                                cx.notify();
                            })
                            .ok();
                        })
                })
                .collect();
            parts.push(form::rows("phone-level-settings", rows, window, cx));
        }
        if let Some(template) = v.template_of(&self.id) {
            let (ws, id) = (self.host.workspace.clone(), template.id.clone());
            let row = Row::new("phone-level-template", t(cx, v3_shell::EDIT_TEMPLATE))
                .value(template.name.clone())
                .opens(move |_, cx| {
                    ws.update(cx, |ws, cx| {
                        ws.lay_over(Over::Template(Some(id.clone())), cx)
                    })
                    .ok();
                });
            parts.push(form::rows("phone-level-more", [row], window, cx));
        }
        let sheet = self
            .choosing
            .map(|setting| self.sheet(v, setting, window, cx));
        let body = div()
            .size_full()
            .child(form::body("phone-level-scroll", false, parts, cx))
            .children(sheet);
        page("phone-level", entry.title.clone().into(), &self.back, cx).render(body, window, cx)
    }
}
