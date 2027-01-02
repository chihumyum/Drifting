//! The settings panel, generated from the registry.
//!
//! It covers the window with a rail of groups and sections
//! on the left (the search field on top), every section in one scroll on
//! the right. Clicking a section jumps there at once; scrolling moves the
//! rail's current item (workspace.md, 「桌面完整 Settings」). Each row is the
//! control its kind calls for (f5-ui.md, 「给设置注册表用的控件约定」).
//!
//! Search matches section names, group headings, each setting's name,
//! description, options and extra search terms in the interface language,
//! ignoring case and runs of white space; the rows that are not stored
//! settings (links, the diagnostics summary, the version) by their names
//! and descriptions. Nothing matching shows nothing (as in the 0.1 client).
//!
//! M08's first batch: 外观, 编辑器 (with a preview set in the editor's
//! settings and 还原推荐样式), 语言, 快捷键 (the shortcut registry; a
//! shortcut is rebound by clicking it and pressing the new keys, Esc
//! cancels), 本地数据 (this build keeps everything on this machine; the
//! crash-report switch and a de-identified diagnostics summary to copy) and
//! 关于 Drifting (version, credits and licences, contact).
//!
//! The layout (2026-12-06, 作者; r1206 Q3 第 3 题 甲 + 纸片): the content
//! is one column on the desk, at most [`COLUMN_MAX`] wide and centred; each
//! section is a slip of paper (the entry page's, `dr_ui::components::paper`)
//! with its name on the desk above it and its section-wide buttons at the
//! right end of that line. A row is the entry page's field row: the name in
//! a column [`NAME_W`] wide, the control [`NAME_GAP`] after it, the
//! description under the control. However wide the window, the name and
//! its control stay as close.

use std::rc::Rc;

use dr_i18n::{Key, keys, normalize};
use dr_platform::diagnostics::{SummaryInput, UpdateSnapshot};
use dr_ui::{
    Theme,
    components::{
        Button, Choice, ColorSwatch, NumberField, Range, SectionHeader, Segmented, Select, Switch,
        color, keeps_caret, menu::section_label, paper, scroll_y,
    },
    fonts::{Role, weight},
    glass::{self, Ground, Kind as GlassKind, Mode, Spec, Tone},
    input::{FieldEvent, TextField},
    sand::{self, Icon},
    style::DrStyled,
    tokens::{menu as m, radius, space, surface},
    touch, walk,
};
use gpui::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, Keystroke, ParentElement, PathPromptOptions,
    Render, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Subscription, Window,
    div, prelude::FluentBuilder as _, px, relative,
};
use serde_json::Value;

use super::Settings;
use super::fonts;
use super::registry::{self, InfoRow, Kind, RowAction, Section, SettingDef};
use crate::keymap::{self, Shortcut};
use crate::strings::{hint, t, tf};
use crate::workspace::{LEADING_INSET, TITLEBAR_HEIGHT};
use crate::{ShellInfo, Strings};

pub enum PanelEvent {
    Close,
}

/// What a line that is a button does.
type Press = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct SettingsPanel {
    focus: FocusHandle,
    search: Entity<TextField>,
    font_family_input: Entity<TextField>,
    system_fonts: Option<Vec<String>>,
    font_status: Option<(bool, SharedString)>,
    replayed_guides: bool,
    query: String,
    scroll: ScrollHandle,
    /// The section open on a phone, which shows one at a time; `None` shows
    /// their list.
    opened: Option<Section>,
    /// The shortcut being recorded, and the keystroke interceptor doing it.
    recording: Option<&'static str>,
    interceptor: Option<Subscription>,
    /// A refused rebinding: the shortcut and why.
    conflict: Option<(&'static str, SharedString)>,
    /// The section last pressed in the rail or asked for from outside, until
    /// the author scrolls: the last ones cannot come to the top.
    pressed: Option<usize>,
    /// The sections, in the order of [`Section::ALL`], for the keyboard to go
    /// to from the rail.
    places: [FocusHandle; Section::ALL.len()],
    /// The diagnostics summary was copied (or could not be).
    copied: Option<bool>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PanelEvent> for SettingsPanel {}

impl Focusable for SettingsPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// The sections a query leaves, and in each the settings it matches
/// (`None` for a section matched by its own name: all of it).
pub fn search(query: &str, strings: &dr_i18n::I18n) -> Vec<(Section, Option<Vec<&'static str>>)> {
    let q = normalize(query);
    let hit = |key: Key| strings.contains(key, &q);
    Section::ALL
        .into_iter()
        .filter_map(|section| {
            if q.is_empty() || hit(section.label()) || hit(section.group()) {
                return Some((section, None));
            }
            let mut found: Vec<&'static str> = registry::in_section(section)
                .filter(|def| matches(def, &q, strings))
                .map(|def| def.key)
                .collect();
            if section == Section::Keys {
                found.extend(
                    keymap::listed_shortcuts()
                        .filter(|s| s.listed.is_some_and(|(l, d)| hit(l) || hit(d)))
                        .map(|s| s.id),
                );
            }
            found.extend(
                registry::info_in(section)
                    .filter(|r| {
                        hit(r.label)
                            || r.description.is_some_and(hit)
                            || r.group.is_some_and(hit)
                            || registry::button_words(r.id).iter().any(|word| hit(*word))
                            || normalize(r.id).contains(&q)
                    })
                    .map(|r| r.id),
            );
            (!found.is_empty()).then_some((section, Some(found)))
        })
        .collect()
}

fn matches(def: &SettingDef, q: &str, strings: &dr_i18n::I18n) -> bool {
    let hit = |key: Key| strings.contains(key, q);
    hit(def.label)
        || def.description.is_some_and(hit)
        || def.group.is_some_and(hit)
        || def.search.iter().any(|term| normalize(term).contains(q))
        || match def.kind {
            Kind::Choice(options) => options.iter().any(|o| hit(o.label)),
            Kind::Locale => {
                hit(keys::settings::appearance::SYSTEM)
                    || dr_i18n::Locale::ALL
                        .iter()
                        .any(|l| normalize(l.native_name()).contains(q))
            }
            _ => false,
        }
}

impl SettingsPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = hint(keys::settings::SEARCH_PLACEHOLDER);
        let search = cx.new(|cx| {
            TextField::new("settings-search", window, cx)
                .placeholder(placeholder)
                .icon(Icon::Search)
        });
        let font_placeholder = hint(keys::settings::editor::FONT_SYSTEM_MANUAL_PLACEHOLDER);
        let initial_font = Settings::read(cx)
            .str(registry::FONT_FAMILY)
            .unwrap_or_default();
        let font_family_input = cx.new(|cx| {
            TextField::new("settings-font-family-manual", window, cx)
                .small()
                .placeholder(font_placeholder)
                .with_text(initial_font.clone())
                .kept(initial_font)
        });
        let font_sub = cx.subscribe(&font_family_input, |panel, field, event, cx| {
            if let FieldEvent::Submitted(text) = event {
                let trimmed = text.trim().to_owned();
                field.update(cx, |f, _| f.set_kept(trimmed.clone()));
                if !trimmed.is_empty() {
                    set(registry::FONT_SOURCE, Value::from("system"), cx);
                    set(registry::FONT_FAMILY, Value::from(trimmed), cx);
                    panel.font_status = None;
                    cx.notify();
                } else {
                    field.update(cx, |f, cx| f.set_text("", cx));
                }
            }
        });
        let subscription = cx.subscribe_in(&search, window, |panel, field, event, window, cx| {
            match event {
                FieldEvent::Changed(text) => {
                    panel.query = text.clone();
                    panel.pressed = None;
                    panel.scroll.set_offset(gpui::point(px(0.0), px(0.0)));
                    cx.notify();
                }
                FieldEvent::Cancelled => {
                    if panel.query.is_empty() {
                        cx.emit(PanelEvent::Close);
                    } else {
                        panel.query.clear();
                        field.update(cx, |f, cx| f.set_text("", cx));
                        cx.notify();
                    }
                }
                FieldEvent::Submitted(_) | FieldEvent::Blurred => {}
            }
            let _ = window;
        });
        let settings = cx.observe_global::<Settings>(|_, cx| cx.notify());
        let theme_settings = cx.observe_global::<dr_ui::theme::ThemeSettings>(|_, cx| cx.notify());
        let strings = cx.observe_global::<Strings>(|_, cx| cx.notify());
        SettingsPanel {
            focus: cx.focus_handle(),
            search,
            font_family_input,
            system_fonts: None,
            font_status: None,
            replayed_guides: false,
            query: String::new(),
            scroll: ScrollHandle::new(),
            opened: None,
            recording: None,
            interceptor: None,
            conflict: None,
            pressed: None,
            places: Section::ALL.map(|_| cx.focus_handle()),
            copied: None,
            _subscriptions: vec![subscription, font_sub, settings, theme_settings, strings],
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        // On a phone the search field would bring the keyboard up.
        if touch::is_phone(cx) {
            self.focus.focus(window, cx);
            return;
        }
        self.search.read(cx).focus_handle(cx).focus(window, cx);
    }

    fn import_custom_font(&mut self, cx: &mut Context<Self>) {
        let prompt = dr_ui::files::choose(
            PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: None,
            },
            fonts::FONT_EXTENSIONS,
            cx,
        );
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = prompt.await else {
                return;
            };
            let Some(path) = paths.first() else {
                return;
            };
            let _ = this.update(cx, |panel, cx| match fonts::import_font_file(path, cx) {
                Ok(_family) => {
                    panel.font_status =
                        Some((true, t(cx, keys::settings::editor::FONT_IMPORT_DONE)));
                    cx.notify();
                }
                Err(err_key) => {
                    panel.font_status = Some((false, t(cx, err_key)));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    /// Searches for `text`, as if typed into the field.
    pub fn set_query(&mut self, text: &str, cx: &mut Context<Self>) {
        self.query = text.to_owned();
        self.search.update(cx, |f, cx| f.set_text(text, cx));
        cx.notify();
    }

    /// Starts recording a new binding for the shortcut `id`.
    pub fn record(&mut self, id: &'static str, cx: &mut Context<Self>) {
        self.recording = Some(id);
        self.conflict = None;
        let this = cx.entity().downgrade();
        self.interceptor = Some(cx.intercept_keystrokes(move |event, window, cx| {
            let keystroke = event.keystroke.clone();
            if this
                .update(cx, |panel, cx| panel.recorded(&keystroke, window, cx))
                .unwrap_or(false)
            {
                cx.stop_propagation();
            }
        }));
        cx.notify();
    }

    /// A key pressed while recording. Returns whether it was taken.
    fn recorded(&mut self, keystroke: &Keystroke, _: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.recording else {
            return false;
        };
        let os = cx.platform_info().os;
        if keystroke.key == "escape" && !keystroke.modifiers.modified() {
            self.stop_recording(cx);
            return true;
        }
        let Some(keys) = keymap::portable(keystroke, os) else {
            // A key that types text: not a shortcut; keep listening.
            return true;
        };
        let overrides = Settings::read(cx).key_bindings();
        let taken = keymap::conflict(id, &keys, os, &overrides)
            .and_then(keymap::name)
            .or_else(|| keymap::taken_in_the_text(&keys, os, cx));
        if let Some(action) = taken {
            let app = cx
                .try_global::<ShellInfo>()
                .map_or("Drifting", |info| info.app_name);
            let action = tf(cx, action, &[("app", &app)]);
            let message = tf(
                cx,
                keys::settings::keys::CONFLICT,
                &[
                    ("accelerator", &keymap::display(&keys, os)),
                    ("action", &action),
                ],
            );
            self.conflict = Some((id, message));
            self.stop_recording(cx);
            return true;
        }
        Settings::update(cx, |file| file.set_key_binding(id, Some(&keys)));
        let overrides = Settings::read(cx).key_bindings();
        keymap::apply(&overrides, cx);
        self.stop_recording(cx);
        true
    }

    /// What the last recording could not take, and why.
    pub fn conflict(&self) -> Option<(&'static str, SharedString)> {
        self.conflict.clone()
    }

    fn stop_recording(&mut self, cx: &mut Context<Self>) {
        self.recording = None;
        self.interceptor = None;
        cx.notify();
    }
}

impl Render for SettingsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let phone = touch::is_phone(cx);
        let requested = super::take_requested_section(window, cx);
        if requested.is_some_and(|(_, clear)| clear) {
            self.query.clear();
            self.search.update(cx, |field, cx| field.set_text("", cx));
        }
        let requested = requested.map(|(section, _)| section);
        // With only a keyboard: Tab goes through everything on the page
        // (XPL-002), the rail, then each section's rows.
        let _walking = (!phone).then(walk::walking);
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let page = theme.density.page();
        let reports = super::can_send_crash_reports(cx);
        let agent = dr_ui::agent::shown(cx);
        let found: Vec<_> = search(&self.query, Strings::get(cx))
            .into_iter()
            .filter(|(section, _)| {
                !matches!(
                    section,
                    Section::Account | Section::Models | Section::Agent | Section::Skill
                ) || super::has_module_section(*section, cx)
            })
            .filter(|(section, _)| agent || !section.is_the_agents())
            .filter(|(section, _)| !phone || *section != Section::Keys)
            // A section found by a row that is not on the page is not found.
            .filter_map(|(section, only)| match only {
                Some(mut keys) => {
                    keys.retain(|key| {
                        !left_out(key, phone, reports, agent)
                            && (*key != UPDATES || super::has_updates_row(cx))
                    });
                    (!keys.is_empty()).then_some((section, Some(keys)))
                }
                None => Some((section, None)),
            })
            .collect();
        if phone {
            if requested.is_some() {
                self.opened = requested;
            }
            return self.phone(&found, window, cx);
        }
        if let Some(section) = requested
            && let Some(index) = found
                .iter()
                .position(|(candidate, _)| *candidate == section)
        {
            self.scroll.scroll_to_top_of_item(index);
            self.pressed = Some(index);
        }
        let current = self
            .pressed
            .filter(|index| *index < found.len())
            .unwrap_or_else(|| self.scroll.top_item());
        let entity = cx.entity();
        let rail = rail(&found, current, &self.search, entity, window, cx);
        // The sections stay the scroll's own children (the rail follows
        // them by index), each centred in it; section slips keep COLUMN_MAX
        // while the Editor preview paper sits directly on the desk so
        // widening page_width can extend past COLUMN_MAX (2026-12-09).
        let mut sections = scroll_y("settings-content")
            .flex_1()
            .min_w_0()
            .h_full()
            .track_scroll(&self.scroll)
            .on_scroll(cx.listener(|panel, _, _, cx| {
                if panel.pressed.take().is_some() {
                    cx.notify();
                }
            }))
            .flex()
            .flex_col()
            .items_center()
            .px(px(page.page_inset))
            .pb(px(120.0));
        for (section, only) in &found {
            sections = sections.child(self.section(*section, only.as_deref(), window, cx));
        }
        if found.is_empty() {
            sections = sections.child(nothing_found(&theme, cx).pt(px(page.section_gap)));
        }
        let place = div()
            .id("settings")
            .on_action(
                cx.listener(|panel, _: &crate::actions::FindInEditor, window, cx| {
                    panel.focus(window, cx);
                }),
            )
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .flex_row()
            .child(rail)
            // The content lies on the desk too; each section's slip
            // declares its own paper.
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .pt(px(TITLEBAR_HEIGHT))
                    .border_l(px(surface::HAIRLINE))
                    .border_color(p.subtle_hairline())
                    .child(sections)
                    .child(keeps_caret(&self.scroll)),
            );
        let place = walk::walk(place.bg(p.desk.solid()), &self.focus);
        glass::surface(Ground::flat(p.desk), place).into_any_element()
    }
}

/// Nothing in settings has the words that were typed.
fn nothing_found(theme: &Theme, cx: &App) -> gpui::Stateful<gpui::Div> {
    let words = t(cx, keys::global_search::NO_RESULTS);
    div()
        .id("settings-nothing")
        .debug_selector(|| "settings-nothing".into())
        .role(gpui::Role::Status)
        .aria_label(words.clone())
        .w_full()
        .max_w(px(COLUMN_MAX))
        .font_role(Role::Ui)
        .type_px(theme.scale.secondary, theme.scale.line_body)
        .text_color(theme.palette.muted().solid())
        .child(words)
}

/// Settings closes before a dialog comes up over the page. On a phone what
/// comes up is a page or a card over this one, and the way back from it is
/// here.
fn make_way(panel: &Entity<SettingsPanel>, cx: &mut App) {
    if !touch::is_phone(cx) {
        panel.update(cx, |_, cx| cx.emit(PanelEvent::Close));
    }
}

/// The rows this app has nothing for: a phone's, the switch of the crash
/// reports of a build that sends none, and how the Agent's edits come up in
/// an app without it.
fn left_out(id: &str, phone: bool, reports: bool, agent: bool) -> bool {
    (phone && off_the_phone(id))
        || (id == registry::CRASH_REPORTS && !reports)
        || (id == registry::AGENT_EDIT_REVEAL_ANIMATION && !agent)
}

/// The row a build that looks for newer versions puts in 关于
/// ([`super::set_updates_row`]): the desktop's and Android's.
const UPDATES: &str = "about.update";

/// What a phone has no use for: the window's own sizes, what only a Tab key
/// does, and what runs beside the app on a computer.
fn off_the_phone(id: &str) -> bool {
    matches!(
        id,
        registry::TEXT_SIZE
            | registry::DENSITY
            | registry::PAGE_WIDTH
            | registry::TAB_INDENT_WIDTH
            | "agent.mcpAccess"
            | "local.markdown_folder"
            | "appearance.replay_guides"
    )
}

/// What a row explains itself with. A phone has no Esc key and no pointer to
/// rest on a link, so the rows that tell of them have a sentence without.
fn description(def: &SettingDef, phone: bool) -> Option<Key> {
    use keys::phone_settings as on_phone;
    if phone {
        match def.key {
            registry::AUTO_IMMERSIVE => return Some(on_phone::AUTO_IMMERSIVE_DESC),
            registry::ENTITY_LINK_COLOR_MODE => return Some(on_phone::ENTITY_LINK_STYLE_DESC),
            registry::ENTITY_LINK_HIGHLIGHT_MODE => {
                return Some(on_phone::ENTITY_LINK_HIGHLIGHT_DESC);
            }
            _ => {}
        }
    }
    def.description
}

/// The options a phone does not offer: a link coloured only under a resting
/// pointer (仅悬停时) would never be.
fn option_off_the_phone(key: &str, value: &str) -> bool {
    key == registry::ENTITY_LINK_COLOR_MODE && value == "hover"
}

impl SettingsPanel {
    /// On a phone: the list of sections, or the one opened from it.
    fn phone(
        &mut self,
        found: &[(Section, Option<Vec<&'static str>>)],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let opened = self
            .opened
            .and_then(|open| found.iter().find(|(section, _)| *section == open));
        let entity = cx.entity();
        let list = touch::Page::new(
            "settings-list-page",
            t(cx, keys::v3_shell::SETTINGS),
            t(cx, keys::shell_ui::BACK_PLAIN),
            move |_, cx| entity.update(cx, |_, cx| cx.emit(PanelEvent::Close)),
        )
        .render(
            scroll_y("settings-list")
                .size_full()
                .px(px(PHONE_INSET))
                .pb(px(touch::edge(cx) + PHONE_FOOT))
                .child(self.phone_list(found, window, cx)),
            window,
            cx,
        );
        // The section stands over the list it was opened from.
        let page = opened.cloned().map(|(section, only)| {
            let entity = cx.entity();
            let body = self.section(section, only.as_deref(), window, cx);
            touch::Page::new(
                ElementId::Name(format!("settings-{}-page", section.slug()).into()),
                t(cx, section.label()),
                t(cx, keys::shell_ui::BACK_PLAIN),
                move |window, cx| {
                    window.blur(cx);
                    entity.update(cx, |panel, cx| {
                        panel.opened = None;
                        cx.notify();
                    })
                },
            )
            .render(
                touch::in_sight(
                    scroll_y(ElementId::Name(
                        format!("settings-page-{}", section.slug()).into(),
                    ))
                    .size_full()
                    .px(px(PHONE_INSET))
                    .pb(px(touch::edge(cx) + PHONE_FOOT))
                    .child(body),
                ),
                window,
                cx,
            )
        });
        div()
            .id("settings")
            .track_focus(&self.focus)
            .absolute()
            .inset_0()
            .occlude()
            .child(list)
            .children(page)
            .into_any_element()
    }

    /// The search, the account, then each group's sections on one slip.
    fn phone_list(
        &self,
        found: &[(Section, Option<Vec<&'static str>>)],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let theme = Theme::of(window, cx);
        let mut list = div()
            .flex()
            .flex_col()
            .pt(px(8.0))
            .child(self.search.clone());
        if found.is_empty() {
            list = list.child(nothing_found(&theme, cx).pt(px(18.0)));
        }
        if found
            .iter()
            .any(|(section, _)| *section == Section::Account)
        {
            list = list.child(self.phone_account(&theme, window, cx));
        }
        let mut groups: Vec<(Key, Vec<Section>)> = Vec::new();
        for (section, _) in found {
            if *section == Section::Account {
                continue;
            }
            match groups.last_mut() {
                Some((group, sections)) if *group == section.group() => sections.push(*section),
                _ => groups.push((section.group(), vec![*section])),
            }
        }
        for (i, (group, sections)) in groups.into_iter().enumerate() {
            let rows: Vec<AnyElement> = sections
                .into_iter()
                .enumerate()
                .map(|(i, section)| self.phone_row(section, i > 0, &theme, window, cx))
                .collect();
            list = list.child(
                div()
                    .pt(px(18.0))
                    .child(paper::label(t(cx, group), &theme).pb(px(paper::LABEL_GAP)))
                    .child(glass::surface(
                        Ground::flat(theme.palette.paper),
                        paper::slip_box(
                            ElementId::Name(format!("settings-group-{i}").into()),
                            theme.palette,
                        )
                        .gap(px(0.0))
                        .px(px(theme.density.page().slip_pad_x))
                        .children(rows),
                    )),
            );
        }
        list
    }

    /// Opens `section` from the list.
    fn open_section(&self, section: Section, cx: &mut Context<Self>) -> Press {
        let entity = cx.entity();
        Rc::new(move |window, cx| {
            window.blur(cx);
            entity.update(cx, |panel, cx| {
                panel.opened = Some(section);
                cx.notify();
            })
        })
    }

    /// The account, over the groups: who is signed in, or that no one is.
    fn phone_account(
        &self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (p, s) = (theme.palette, theme.scale);
        let open = self.open_section(Section::Account, cx);
        let status =
            crate::account::status_line(cx).unwrap_or_else(|| t(cx, keys::user_menu::LOCAL_STATUS));
        div()
            .id("rail-account")
            .debug_selector(|| "rail-account".into())
            .role(gpui::Role::Button)
            .aria_label(t(cx, Section::Account.label()))
            .mt(px(8.0))
            .py(px(12.0))
            .px(px(2.0))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(14.0))
            .cursor_pointer()
            .on_click(move |_, window, cx| open(window, cx))
            .child(crate::account::avatar(46.0, window, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .font_role(Role::Structure)
                            .weight(weight::MEDIUM)
                            .type_px(theme.scale.title - 2.0, theme.scale.line_title - 2.0)
                            .text_color(p.ink(1).solid())
                            .child(crate::account::display_name(cx)),
                    )
                    .child(
                        div()
                            .truncate()
                            .font_role(Role::Ui)
                            .type_px(s.caption + 1.0, s.line_caption + 2.0)
                            .text_color(p.muted().solid())
                            .child(status),
                    ),
            )
            .child(sand::icon(Icon::ChevronRight, 14.0, p.muted().solid()))
            .into_any_element()
    }

    fn phone_row(
        &self,
        section: Section,
        rule: bool,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (p, s) = (theme.palette, theme.scale);
        let open = self.open_section(section, cx);
        // What it is set to, where one word says it.
        let value = match section {
            Section::Appearance => choice_label(registry::THEME, cx),
            Section::Language => super::language_names(cx)
                .into_iter()
                .nth(super::language_index(cx)),
            _ => None,
        };
        glass::glass_box(
            ElementId::Name(format!("rail-{}", section.slug()).into()),
            GlassKind::Hidden,
            Mode::default(),
            false,
            Spec::new(Tone::Clear, radius::MENU_ROW),
            window,
            cx,
        )
        .debug_selector(move || format!("rail-{}", section.slug()))
        .role(gpui::Role::Button)
        .aria_label(t(cx, section.label()))
        .min_h(px(PHONE_ROW))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .when(rule, |el| {
            el.border_t(px(surface::HAIRLINE))
                .border_color(p.subtle_hairline())
        })
        .cursor_pointer()
        .font_role(Role::Ui)
        .type_px(s.menu_text, s.menu_line)
        .text_color(p.ink(1).solid())
        .child(sand::icon(section_icon(section), 20.0, p.ink(2).solid()))
        .child(div().flex_1().min_w_0().child(t(cx, section.label())))
        .children(value.map(|value: SharedString| {
            div()
                .flex_none()
                .type_px(s.secondary, s.menu_line)
                .text_color(p.ink(3).solid())
                .child(value)
        }))
        .child(sand::icon(Icon::ChevronRight, 14.0, p.muted().solid()))
        .on_click(move |_, window, cx| open(window, cx))
        .into_any_element()
    }
}

/// The words of what a fixed-choice setting is set to.
fn choice_label(key: &'static str, cx: &App) -> Option<SharedString> {
    let def = registry::find(key)?;
    let Kind::Choice(options) = def.kind else {
        return None;
    };
    let value = Settings::read(cx).str(key).unwrap_or_default();
    options
        .iter()
        .find(|o| o.value == value)
        .or(options.first())
        .map(|o| t(cx, o.label))
}

fn section_icon(section: Section) -> Icon {
    match section {
        Section::Account => Icon::NameSeal,
        Section::Appearance => Icon::Enso,
        Section::Editor => Icon::BrushWriting,
        Section::Language => Icon::Wen,
        Section::Keys => Icon::MovableType,
        Section::Models => Icon::DharmaWheel,
        Section::Agent => Icon::Shikigami,
        Section::Skill => Icon::FileText,
        Section::LocalData => Icon::Folder,
        Section::About => Icon::OpenBook,
    }
}

fn section_subsections(section: Section) -> Vec<Key> {
    let mut groups: Vec<Key> = Vec::new();
    for def in registry::in_section(section) {
        if let Some(g) = def.group
            && !groups.contains(&g)
        {
            groups.push(g);
        }
    }
    for info in registry::info_in(section) {
        if let Some(g) = info.group
            && !groups.contains(&g)
        {
            groups.push(g);
        }
    }
    groups
}

fn rail(
    found: &[(Section, Option<Vec<&'static str>>)],
    current: usize,
    search: &Entity<TextField>,
    panel: Entity<SettingsPanel>,
    window: &mut Window,
    cx: &mut Context<SettingsPanel>,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let p = theme.palette;
    let s = theme.scale;
    let page = theme.density.page();
    let row_h = (s.menu_row - page.rail_row_less).max(24.0);
    let go_to = |index: usize, section: Section| {
        let panel = panel.clone();
        move |e: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
            panel.update(cx, |panel, cx| {
                panel.scroll.scroll_to_top_of_item(index);
                panel.pressed = Some(index);
                cx.notify();
            });
            // The keyboard goes there too, to the first thing in it.
            if matches!(e, gpui::ClickEvent::Keyboard(_)) {
                let place = panel.read(cx).place(section).clone();
                window.focus(&place, cx);
                walk::step(&place, false, window, cx);
            }
        }
    };
    let closing = panel.clone();
    let back = div()
        .flex_none()
        .h(px(TITLEBAR_HEIGHT))
        .flex()
        .items_center()
        .child(
            div().debug_selector(|| "settings-close".into()).child(
                Button::new("settings-close", t(cx, keys::shell_ui::BACK_PLAIN))
                    .text()
                    .small()
                    .icon(Icon::ArrowBack)
                    .on_click(move |_, _, cx| {
                        closing.update(cx, |_, cx| cx.emit(PanelEvent::Close));
                    }),
            ),
        );
    let mut col = div()
        .id("settings-rail")
        .flex_none()
        .w(px(m::WIDTH_STANDARD))
        .h_full()
        .pt(px(TITLEBAR_HEIGHT))
        .px(px(m::ROW_INSET))
        .flex()
        .flex_col()
        .gap(px(if page.rail_row_less > 0.0 { 1.0 } else { 2.0 }))
        .child(
            div()
                .absolute()
                .top_0()
                .left(px(LEADING_INSET))
                .right(px(8.0))
                .h(px(TITLEBAR_HEIGHT))
                .overflow_hidden()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap_x(px(6.0))
                .child(back)
                // Beside the way back where both fit; in a language where they
                // do not (Zurück, Einstellungen) it wraps out of this one line,
                // whole, instead of ending in an ellipsis.
                .child(
                    div()
                        .debug_selector(|| "settings-title".into())
                        .flex_none()
                        .h(px(TITLEBAR_HEIGHT))
                        .flex()
                        .items_center()
                        .whitespace_nowrap()
                        .font_role(Role::Structure)
                        .weight(weight::BOLD)
                        .type_px(s.secondary, s.line_body)
                        .text_color(p.ink(3).solid())
                        .child(t(cx, keys::v3_shell::SETTINGS)),
                ),
        )
        .child(div().px(px(4.0)).pb(px(8.0)).child(search.clone()));
    let mut group: Option<Key> = None;
    for (i, (section, only)) in found.iter().enumerate() {
        if group != Some(section.group()) {
            group = Some(section.group());
            col = col.child(
                div()
                    .pt(px(if page.rail_row_less > 0.0 { 5.0 } else { 8.0 }))
                    .child(section_label(t(cx, section.group()), &theme)),
            );
        }
        let selected = i == current;
        let selector = format!("settings-rail-{}", section.slug());
        let row = glass::glass_box(
            ElementId::Name(format!("rail-{}", section.slug()).into()),
            GlassKind::Hidden,
            Mode::default(),
            selected,
            Spec::new(Tone::Clear, radius::MENU_ROW),
            window,
            cx,
        )
        .debug_selector(move || selector)
        .role(gpui::Role::Button)
        .aria_label(t(cx, section.label()))
        .aria_selected(selected)
        .h(px(row_h))
        .px(px(m::ROW_PAD_X))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(m::ICON_GAP))
        .cursor_pointer()
        .font_role(Role::Ui)
        .type_px(s.menu_text, s.menu_line)
        .text_color(if selected { p.ink(1) } else { p.ink(2) }.solid())
        .child(sand::icon(
            section_icon(*section),
            14.0,
            if selected { p.ink(1) } else { p.muted() }.solid(),
        ))
        .child(t(cx, section.label()))
        .on_click(go_to(i, *section));
        let id = ElementId::Name(format!("rail-{}", section.slug()).into());
        col = col.child(walk::stop(row, &id, radius::MENU_ROW, selected, window, cx));
        if selected && only.is_none() {
            let subs = section_subsections(*section);
            if subs.len() > 1 {
                let sub_py = if page.rail_row_less > 0.0 { 2.0 } else { 3.0 };
                for (sub_i, sub_key) in subs.into_iter().enumerate() {
                    col = col.child(
                        div()
                            .id(ElementId::Name(
                                format!("rail-sub-{}-{sub_i}", section.slug()).into(),
                            ))
                            .pl(px(m::ROW_PAD_X + 20.0))
                            .pr(px(m::ROW_PAD_X))
                            .py(px(sub_py))
                            .rounded(px(radius::SM))
                            .cursor_pointer()
                            .hover(|st| st.bg(p.wash_hover()))
                            .font_role(Role::Ui)
                            .type_px(s.caption, s.line_caption)
                            .text_color(p.muted().solid())
                            .child(t(cx, sub_key))
                            .on_click(go_to(i, *section)),
                    );
                }
            }
        }
    }
    col.into_any_element()
}

impl SettingsPanel {
    fn place(&self, section: Section) -> &FocusHandle {
        let at = Section::ALL.iter().position(|s| *s == section);
        &self.places[at.expect("every section is in ALL")]
    }

    fn section(
        &mut self,
        section: Section,
        only: Option<&[&'static str]>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let s = theme.scale;
        // The section's name on the desk above its slip, its section-wide
        // buttons at the right end of the line. The line keeps the name's
        // height, so a button coming or going moves nothing under it.
        let head = div()
            .h(px(s.secondary + 5.0))
            .mb(px(paper::LABEL_GAP))
            .flex()
            .flex_row()
            .items_center();
        // A phone's page is already under its name; only what the line does
        // is left of it.
        let named = touch::is_phone(cx);
        let own = super::section_head(section, window, cx);
        let bare = named && own.is_none();
        let mut head = match own {
            Some(own) => head.child(div().flex_1().child(own)),
            None if named => head.child(div().flex_1()),
            None => head.child(paper::label(t(cx, section.label()), &theme).flex_1()),
        };
        // On a phone it stands on its first heading's line, under the preview.
        let mut reset = (section == Section::Editor && editor_changed(cx)).then(|| {
            Button::new(
                "editor-reset-style",
                t(cx, keys::settings::editor::RESET_STYLE),
            )
            .text()
            .small()
            .on_click(|_, _, cx| reset_editor_style(cx))
            .into_any_element()
        });
        if !named && let Some(reset) = reset.take() {
            head = head.child(reset);
        }
        if section == Section::Keys && !Settings::read(cx).key_bindings().is_empty() {
            head = head.child(
                Button::new("keys-reset-all", t(cx, keys::settings::keys::RESET_ALL))
                    .text()
                    .small()
                    .on_click(|_, _, cx| {
                        Settings::update(cx, |file| file.reset_key_bindings());
                        let overrides = Settings::read(cx).key_bindings();
                        keymap::apply(&overrides, cx);
                    }),
            );
        }
        let mut slip = Slip::default();
        let phone = touch::is_phone(cx);
        let reports = super::can_send_crash_reports(cx);
        let agent = dr_ui::agent::shown(cx);
        let wanted = |key: &str| {
            only.is_none_or(|keys| keys.contains(&key)) && !left_out(key, phone, reports, agent)
        };
        let mut tagline = None;
        match section {
            Section::Keys => {
                let count = keymap::listed_shortcuts().count();
                slip.heading(
                    tf(
                        cx,
                        keys::settings::keys::ALL_ACTIONS_SHORT,
                        &[("count", &count)],
                    ),
                    &theme,
                );
                for shortcut in keymap::listed_shortcuts().filter(|s| wanted(s.id)) {
                    let row = self.shortcut_row(shortcut, window, cx);
                    slip.row(row, &theme);
                }
            }
            Section::About => {
                if only.is_none() {
                    slip.other(about_header(&theme, cx));
                }
                self.info_rows(
                    &mut slip,
                    section,
                    &|_| true,
                    &mut None,
                    &wanted,
                    window,
                    cx,
                );
                if only.is_none() {
                    // Under the slip, on the desk.
                    tagline = Some(
                        div()
                            .pt(px(28.0))
                            .px(px(2.0))
                            .font_role(Role::Structure)
                            .type_px(s.secondary, s.line_body)
                            .text_color(p.muted().solid())
                            .child(t(cx, keys::settings::about::TAGLINE)),
                    );
                }
            }
            _ => {
                if section == Section::LocalData && only.is_none() {
                    slip.other(local_intro(&theme, cx));
                }
                // Rows under no heading open the section (本地数据's backup
                // and restore).
                let mut heading: Option<Key> = None;
                // On a phone the Agent's page opens with its model, as the
                // rest of it is a long way down.
                let settings_first = phone && section == Section::Agent;
                if !settings_first {
                    self.info_rows(
                        &mut slip,
                        section,
                        &|r| r.group.is_none(),
                        &mut heading,
                        &wanted,
                        window,
                        cx,
                    );
                }
                // The settings under no heading come before the headed ones
                // (r1206: 界面字号 sat after 强调色 and read as part of it).
                let (loose, headed): (Vec<&'static SettingDef>, Vec<&'static SettingDef>) =
                    registry::in_section(section)
                        .filter(|d| wanted(d.key))
                        .partition(|d| d.group.is_none());
                for def in loose.into_iter().chain(headed) {
                    if def.key == registry::FONT_FAMILY {
                        continue;
                    }
                    if matches!(def.kind, Kind::Module(_)) {
                        if let Some(control) = super::module_row(def.key, window, cx) {
                            let mut row = Row::new(def.key, t(cx, def.label), control);
                            row.description = def.description.map(|key| t(cx, key));
                            slip.row(row, &theme);
                        }
                        continue;
                    }
                    if let Some(group) = def.group
                        && def.group != heading
                    {
                        heading = def.group;
                        slip.heading_with(t(cx, group), reset.take(), &theme);
                    }
                    let control = control(def, window, cx);
                    let mut row = Row::new(def.key, t(cx, def.label), control);
                    row.description = description(def, phone).map(|d| t(cx, d));
                    // A row of swatches is the slip's width, under its name.
                    row.wide = matches!(def.kind, Kind::ColorMap(_));
                    row.beside = matches!(def.kind, Kind::Switch | Kind::OptionalColor);
                    if def.key == registry::FONT_SOURCE
                        && let Some(detail) = self.font_detail_row(window, cx)
                    {
                        row.under.push(detail);
                    }
                    slip.row(row, &theme);
                }
                if settings_first {
                    self.info_rows(
                        &mut slip,
                        section,
                        &|r| r.group.is_none(),
                        &mut heading,
                        &wanted,
                        window,
                        cx,
                    );
                }
                // Under the settings' last heading when they share it (数据使用).
                self.info_rows(
                    &mut slip,
                    section,
                    &|r| r.group.is_some(),
                    &mut heading,
                    &wanted,
                    window,
                    cx,
                );
                if section == Section::LocalData && only.is_none() {
                    slip.other(
                        div()
                            .pt(px(16.0))
                            .font_role(Role::Ui)
                            .type_px(s.caption, s.line_caption)
                            .text_color(p.muted().solid())
                            .child(t(cx, kept_words(&crate::sync::status(cx), agent)[2]))
                            .into_any_element(),
                    );
                }
            }
        }
        let slug = section.slug();
        let page = theme.density.page();
        let standalone_preview =
            (section == Section::Editor && only.is_none()).then(|| editor_preview(&theme, cx));
        div()
            .id(ElementId::Name(format!("section-{slug}").into()))
            .track_focus(self.place(section))
            .flex_none()
            .w_full()
            .pt(px(page.section_gap))
            .flex()
            .flex_col()
            .items_center()
            .when(!bare, |el| {
                el.child(div().w_full().max_w(px(COLUMN_MAX)).child(head))
            })
            .children(standalone_preview)
            .children(
                slip.paper(slug, &theme)
                    .map(|el| div().w_full().max_w(px(COLUMN_MAX)).child(el)),
            )
            .children(tagline.map(|el| div().w_full().max_w(px(COLUMN_MAX)).child(el)))
            .into_any_element()
    }

    /// The rows of `section` that are not stored settings (those `pick`
    /// takes), under their headings.
    #[allow(clippy::too_many_arguments)]
    fn info_rows(
        &mut self,
        slip: &mut Slip,
        section: Section,
        pick: &dyn Fn(&InfoRow) -> bool,
        heading: &mut Option<Key>,
        wanted: &dyn Fn(&str) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let theme = Theme::of(window, cx);
        for info in registry::info_in(section).filter(|r| pick(r) && wanted(r.id)) {
            if info.action == RowAction::Module {
                // A module draws the whole row itself, the slip's width.
                if let Some(control) = super::module_row(info.id, window, cx) {
                    slip.whole(control, &theme);
                }
                continue;
            }
            // Where the Markdown folder is matters only while it is on; the
            // tour's row only when the app has a tour.
            if (info.action == RowAction::ReplayGuides && crate::pages::guide(cx).is_none())
                || (info.action == RowAction::Updates && !super::has_updates_row(cx))
            {
                continue;
            }
            if info.group.is_some() && info.group != *heading {
                *heading = info.group;
                if let Some(group) = info.group {
                    slip.heading(t(cx, group), &theme);
                }
            }
            if info.action == RowAction::Updates {
                if let Some(updates) = super::updates_row(window, cx) {
                    let p = theme.palette;
                    let s = theme.scale;
                    // With nothing to press, the words take the control's
                    // place on the name's line instead of hanging under an
                    // empty slot.
                    let mut row = match updates.control {
                        Some(control) => {
                            let mut row = Row::new(info.id, t(cx, info.label), control);
                            row.description = updates.description;
                            row
                        }
                        None => Row::new(
                            info.id,
                            t(cx, info.label),
                            div()
                                .min_w_0()
                                .max_w(px(DESCRIPTION_EMS * s.caption))
                                .font_role(Role::Ui)
                                .type_px(s.caption, s.line_caption)
                                .text_color(p.muted().solid())
                                .children(updates.description)
                                .into_any_element(),
                        ),
                    };
                    if let Some(notes) = updates.notes {
                        row.under.push(
                            div()
                                .id("settings-update-notes")
                                .w_full()
                                .p(px(10.0))
                                .rounded(px(radius::MD))
                                .bg(p.wash_subtle())
                                .border(px(surface::HAIRLINE))
                                .border_color(p.subtle_hairline())
                                .font_role(Role::Ui)
                                .type_px(s.caption, s.line_caption)
                                .text_color(p.ink(2).solid())
                                .child(dr_ui::text::wrapped(notes))
                                .into_any_element(),
                        );
                    }
                    slip.row(row, &theme);
                }
                continue;
            }
            let control = self.info_control(info, window, cx);
            let description = match (info.action, self.copied) {
                (RowAction::CopyDiagnostics, Some(true)) => {
                    Some(t(cx, keys::settings::privacy::DIAGNOSTICS_COPIED))
                }
                (RowAction::CopyDiagnostics, Some(false)) => {
                    Some(t(cx, keys::settings::privacy::DIAGNOSTICS_COPY_FAILED))
                }

                _ => info.description.map(|d| t(cx, d)),
            };
            let mut row = Row::new(info.id, t(cx, info.label), control);
            row.description = description;
            // On a phone a button that leaves the words their room stands at
            // the line's end, and a line that only leads somewhere is the
            // button.
            row.beside = !matches!(info.action, RowAction::Version | RowAction::FontsCredit);
            if theme.touch()
                && let Some(go) = self.phone_go(info, cx)
            {
                row.control = sand::icon(Icon::ChevronRight, 14.0, theme.palette.muted().solid())
                    .into_any_element();
                row.go = Some(go);
            }
            slip.row(row, &theme);
        }
    }

    /// Where a line of 关于 leads, on a phone.
    fn phone_go(&self, info: &'static InfoRow, cx: &mut Context<Self>) -> Option<Press> {
        match info.action {
            RowAction::Open { url, .. } => Some(Rc::new(move |_, cx| cx.open_url(url))),
            RowAction::Feedback => Some(Rc::new(self.leave_for(crate::actions::SendFeedback, cx))),
            _ => None,
        }
    }

    /// [`make_way`], then `action` is asked of the window: its page or
    /// dialog comes up over what is there.
    fn leave_for(
        &self,
        action: impl gpui::Action + Clone,
        cx: &mut Context<Self>,
    ) -> impl Fn(&mut Window, &mut App) + 'static {
        let panel = cx.entity();
        move |window, cx| {
            make_way(&panel, cx);
            window.dispatch_action(Box::new(action.clone()), cx);
        }
    }

    fn info_control(
        &mut self,
        info: &'static InfoRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        match info.action {
            RowAction::Module => div().into_any_element(),
            RowAction::Open { url, button } => Button::new(
                ElementId::Name(format!("open-{}", info.id).into()),
                t(cx, button),
            )
            .small()
            .on_click(move |_, _, cx| cx.open_url(url))
            .into_any_element(),
            RowAction::CopyDiagnostics => {
                let panel = cx.entity();
                Button::new(
                    "copy-diagnostics",
                    t(cx, keys::settings::privacy::COPY_DIAGNOSTICS),
                )
                .small()
                .on_click(move |_, _, cx| {
                    let summary = diagnostics_summary(cx);
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(summary));
                    panel.update(cx, |p, cx| {
                        p.copied = Some(true);
                        cx.notify();
                    });
                })
                .into_any_element()
            }
            RowAction::Feedback => {
                let panel = cx.entity();
                Button::new("open-feedback", t(cx, keys::settings::about::FEEDBACK))
                    .small()
                    .on_click(move |_, window, cx| {
                        // The dialog comes up over the page.
                        make_way(&panel, cx);
                        window.dispatch_action(Box::new(crate::actions::SendFeedback), cx);
                    })
                    .into_any_element()
            }
            RowAction::Backup | RowAction::Restore => {
                let (id, label) = if info.action == RowAction::Backup {
                    ("open-backup", keys::settings::sync::backup::EXPORT_BUTTON)
                } else {
                    ("open-restore", keys::settings::sync::backup::RESTORE_BUTTON)
                };
                let panel = cx.entity();
                let backup = info.action == RowAction::Backup;
                let button =
                    Button::new(id, t(cx, label))
                        .small()
                        .on_click(move |_, window, cx| {
                            // The dialog comes up over the page.
                            make_way(&panel, cx);
                            if backup {
                                window.dispatch_action(Box::new(crate::actions::BackupLibrary), cx);
                            } else {
                                window
                                    .dispatch_action(Box::new(crate::actions::RestoreLibrary), cx);
                            }
                        });
                // A phone has no folder to open.
                if backup || touch::is_phone(cx) {
                    return button.into_any_element();
                }
                // 「打开恢复前副本」, the 0.1 ghost button beside 恢复….
                let copies = Button::new(
                    "open-pre-restore",
                    t(cx, keys::settings::sync::backup::OPEN_SAFETY),
                )
                .text()
                .small()
                .on_click(|_, _, cx| {
                    if let Some(folder) = pre_restore_folder(cx) {
                        cx.open_with_system(&folder);
                    }
                });
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(button)
                    .child(copies)
                    .into_any_element()
            }

            RowAction::ExportAllMarkdown => {
                let panel = cx.entity();
                Button::new(
                    "export-all-markdown",
                    t(cx, keys::settings::account::EXPORT_ALL_BTN),
                )
                .small()
                .on_click(move |_, window, cx| {
                    make_way(&panel, cx);
                    window
                        .dispatch_action(Box::new(crate::actions::ExportAllRelationalMarkdown), cx);
                })
                .into_any_element()
            }
            RowAction::ImportFiles => {
                let panel = cx.entity();
                let has_lib = cx
                    .try_global::<crate::Services>()
                    .is_some_and(|s| s.library.is_some());
                Button::new("import-files", t(cx, keys::settings::sync::SELECT_FILE))
                    .small()
                    .disabled(!has_lib)
                    .on_click(move |_, window, cx| {
                        make_way(&panel, cx);
                        window.dispatch_action(Box::new(crate::actions::ImportDocuments), cx);
                    })
                    .into_any_element()
            }
            RowAction::FontsCredit => {
                let mut label = "Drifting Sans · Drifting Serif · Sarasa Mono SC".to_owned();
                if let Some((_, family)) = fonts::imported_custom_font(cx) {
                    label.push_str(&format!(" · {family}"));
                }
                div()
                    .min_w_0()
                    .font_role(Role::Index)
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.ink(2).solid())
                    .child(label)
                    .into_any_element()
            }
            RowAction::ReplayGuides => {
                let has_seen = crate::pages::guide(cx).is_some_and(|g| (g.has_seen)(cx))
                    && !self.replayed_guides;
                let panel = cx.entity();
                Button::new(
                    "replay-guides",
                    t(cx, keys::settings::appearance::REPLAY_GUIDES_ACTION),
                )
                .small()
                .disabled(!has_seen)
                .on_click(move |_, _, cx| {
                    if let Some(guide) = crate::pages::guide(cx) {
                        (guide.reset)(cx);
                        panel.update(cx, |p, cx| {
                            p.replayed_guides = true;
                            cx.notify();
                        });
                    }
                })
                .into_any_element()
            }
            // Drawn from M42's hook in `info_rows`.
            RowAction::Updates => div().into_any_element(),
            // Shrinks to the control column and wraps there.
            RowAction::Version => div()
                .min_w_0()
                .font_role(Role::Code)
                .type_px(s.caption, s.line_caption)
                .text_color(p.ink(2).solid())
                .child(version_line(cx))
                .into_any_element(),
        }
    }

    fn font_detail_row(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let source = Settings::read(cx)
            .str(registry::FONT_SOURCE)
            .unwrap_or_else(|| "system-serif".into());
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        match source.as_str() {
            "system" => {
                let list = self
                    .system_fonts
                    .get_or_insert_with(|| fonts::system_font_families(cx))
                    .clone();
                let current = Settings::read(cx)
                    .str(registry::FONT_FAMILY)
                    .unwrap_or_default();
                let mut choices = Vec::with_capacity(list.len() + 1);
                choices.push(Choice::plain(t(
                    cx,
                    keys::settings::editor::FONT_SYSTEM_PLACEHOLDER,
                )));
                choices.extend(list.iter().cloned().map(Choice::plain));
                let selected = list
                    .iter()
                    .position(|n| n == &current)
                    .map(|i| i + 1)
                    .unwrap_or(0);
                let list_for_pick = list;
                let input_sync = self.font_family_input.clone();
                let input_apply = self.font_family_input.clone();
                Some(
                    // Under the source's control, in its column.
                    div()
                        .id("settings-font-system-detail")
                        .w_full()
                        .max_w(px(FONT_DETAIL_MAX))
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            Select::new("settings-system-font-select", choices, selected)
                                .nothing_found(t(cx, keys::global_search::NO_RESULTS))
                                .on_change(move |i, _, cx| {
                                    let chosen = i
                                        .checked_sub(1)
                                        .and_then(|idx| list_for_pick.get(idx))
                                        .cloned()
                                        .unwrap_or_default();
                                    set(registry::FONT_FAMILY, Value::from(chosen.clone()), cx);
                                    input_sync.update(cx, |f, cx| {
                                        f.set_kept(chosen.clone());
                                        f.set_text(chosen, cx)
                                    });
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(self.font_family_input.clone()),
                                )
                                .child(
                                    Button::new(
                                        "settings-font-family-apply",
                                        t(cx, keys::settings::editor::FONT_USE),
                                    )
                                    .small()
                                    .on_click(
                                        move |_, _, cx| {
                                            let text =
                                                input_apply.read(cx).text().trim().to_owned();
                                            if !text.is_empty() {
                                                set(registry::FONT_FAMILY, Value::from(text), cx);
                                            }
                                        },
                                    ),
                                ),
                        )
                        .into_any_element(),
                )
            }
            "custom" => {
                let imported = fonts::imported_custom_font(cx);
                let panel_import = cx.entity();
                let panel_remove = cx.entity();
                let btn_label = if imported.is_some() {
                    t(cx, keys::settings::editor::FONT_REPLACE)
                } else {
                    t(cx, keys::settings::editor::FONT_IMPORT)
                };
                let mut actions = div().flex().flex_row().items_center().gap(px(8.0)).child(
                    Button::new("settings-font-import", btn_label)
                        .small()
                        .on_click(move |_, _, cx| {
                            panel_import.update(cx, |p, cx| p.import_custom_font(cx));
                        }),
                );
                if let Some((_, family)) = &imported {
                    actions = actions
                        .child(
                            div()
                                .font_role(Role::Index)
                                .type_px(s.caption, s.line_caption)
                                .text_color(p.ink(2).solid())
                                .child(family.clone()),
                        )
                        .child(
                            Button::new(
                                "settings-font-remove",
                                t(cx, keys::settings::editor::FONT_REMOVE),
                            )
                            .text()
                            .small()
                            .on_click(move |_, _, cx| {
                                fonts::remove_custom_font(cx);
                                panel_remove.update(cx, |p, cx| {
                                    p.font_status = Some((
                                        true,
                                        t(cx, keys::settings::editor::FONT_REMOVE_DONE),
                                    ));
                                    cx.notify();
                                });
                            }),
                        );
                }
                let mut box_el = div()
                    .id("settings-font-custom-detail")
                    .max_w(px(FONT_DETAIL_MAX))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(actions)
                    .child(
                        div()
                            .font_role(Role::Ui)
                            .type_px(s.caption, s.line_caption)
                            .text_color(p.muted().solid())
                            .child(t(cx, keys::settings::editor::FONT_IMPORT_HELP)),
                    );
                if let Some((ok, msg)) = &self.font_status {
                    box_el = box_el.child(
                        div()
                            .font_role(Role::Ui)
                            .type_px(s.caption, s.line_caption)
                            .text_color(if *ok { p.accent } else { p.danger }.solid())
                            .child(msg.clone()),
                    );
                }
                Some(box_el.into_any_element())
            }
            _ => None,
        }
    }

    fn shortcut_row(
        &mut self,
        shortcut: &'static Shortcut,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Row {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let s = theme.scale;
        let os = cx.platform_info().os;
        let overrides = Settings::read(cx).key_bindings();
        let (label, desc) = shortcut.listed.expect("only listed shortcuts have rows");
        let recording = self.recording == Some(shortcut.id);
        let current: SharedString = if recording {
            t(cx, keys::settings::keys::PRESS_NEW_COMBO)
        } else {
            let keys = shortcut.effective(os, &overrides);
            keys.first()
                .map(|k| keymap::display(k, os))
                .unwrap_or_default()
                .into()
        };
        let id = shortcut.id;
        let entity = cx.entity();
        let chip = Button::new(SharedString::from(format!("key-{id}")), current)
            .small()
            .on_click(move |_, _, cx| entity.update(cx, |panel, cx| panel.record(id, cx)));
        let mut controls = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .child(chip);
        if overrides.contains_key(id) {
            controls = controls.child(
                Button::new(
                    SharedString::from(format!("key-reset-{id}")),
                    t(cx, keys::settings::keys::RESET),
                )
                .text()
                .small()
                .on_click(move |_, _, cx| {
                    Settings::update(cx, |file| file.set_key_binding(id, None));
                    let overrides = Settings::read(cx).key_bindings();
                    keymap::apply(&overrides, cx);
                }),
            );
        }
        let conflict = self
            .conflict
            .as_ref()
            .filter(|(c, _)| *c == id)
            .map(|(_, message)| message.clone());
        let mut row = Row::new(id, t(cx, label), controls.into_any_element());
        row.description = Some(t(cx, desc));
        // What recording says, and a refused binding, under the key.
        if recording {
            row.under.push(
                div()
                    .font_role(Role::Code)
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.accent.solid())
                    .child(t(cx, keys::settings::keys::RECORDING))
                    .into_any_element(),
            );
        }
        if let Some(message) = conflict {
            row.under.push(
                div()
                    .font_role(Role::Ui)
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.danger.solid())
                    .child(message)
                    .into_any_element(),
            );
        }
        row
    }
}

/// A heading inside a slip (强调色, 动效与过渡, 排版 …): the caption, muted.
fn sub_heading(text: SharedString, theme: &Theme) -> gpui::Div {
    let page = theme.density.page();
    div()
        .pt(px(page.sub_heading_top))
        .pb(px(space::S0))
        .child(SectionHeader::new(text))
}

/// 版本 0.2.0-dev · 引擎 GPUI + Loro + SQLite · the platform.
pub fn version_line(cx: &App) -> String {
    let version = cx.try_global::<ShellInfo>().map_or("", |i| i.version);
    format!(
        "{version} · {} GPUI + Loro + SQLite · {}",
        t(cx, keys::settings::about::ENGINE),
        t(cx, keys::settings::update::CHANNEL_DESC),
    )
}

/// The folder the library's pre-restore backups are kept in, made when it
/// is not there yet (the 0.1 client opened it all the same); `None`
/// without a library or when it cannot be made.
pub fn pre_restore_folder(cx: &App) -> Option<std::path::PathBuf> {
    let lib = cx
        .try_global::<crate::Services>()
        .and_then(|s| s.library.as_ref())?;
    let folder = dr_store::Library::pre_restore_dir(lib.library().paths().root.clone());
    match std::fs::create_dir_all(&folder) {
        Ok(()) => Some(folder),
        Err(error) => {
            log::warn!("the pre-restore folder could not be made: {error}");
            None
        }
    }
}

struct UpdateDiagnosticsHook(std::rc::Rc<dyn Fn(&App) -> UpdateSnapshot>);
impl gpui::Global for UpdateDiagnosticsHook {}

/// Registers what the diagnostic summary says about updates: M42's update
/// service does as it starts (`dr_view_update::snapshot`). Only a phase, a
/// version and byte counts ([`UpdateSnapshot`]).
pub fn set_update_diagnostics_hook(cx: &mut App, hook: impl Fn(&App) -> UpdateSnapshot + 'static) {
    cx.set_global(UpdateDiagnosticsHook(std::rc::Rc::new(hook)));
}

/// The de-identified diagnostics summary (the 0.1 client's 脱敏诊断摘要,
/// `dr_platform::diagnostics`, formatVersion 2), the one summary: Settings ›
/// Privacy copies it and the feedback dialog attaches it (2026-12-17 作者定,
/// as 0.1). This build's version and platform, the sync runtime's state
/// ([`crate::sync::diagnostics`]) and the updater's (an idle updater when
/// none registered). No prose, no ids, no paths, no credentials.
pub fn diagnostics_summary(cx: &App) -> String {
    let version = cx
        .try_global::<ShellInfo>()
        .map_or(env!("CARGO_PKG_VERSION"), |info| info.version);
    let mut input = SummaryInput::current(version);
    input.sync = crate::sync::diagnostics(cx);
    if let Some(hook) = cx
        .try_global::<UpdateDiagnosticsHook>()
        .map(|h| h.0.clone())
    {
        input.update = hook(cx);
    }
    dr_platform::diagnostics::summary(&input)
}

/// Whether any editor setting differs from its default.
fn editor_changed(cx: &App) -> bool {
    let file = Settings::read(cx);
    let phone = touch::is_phone(cx);
    registry::in_section(Section::Editor).any(|d| {
        match phone.then(|| registry::phone_default(d)).flatten() {
            Some(own) => file.stored(d, None).is_some_and(|v| v != own),
            None => file.is_changed(d, None),
        }
    })
}

/// 还原推荐样式: every editor setting back to its default.
pub fn reset_editor_style(cx: &mut App) {
    Settings::update(cx, |file| {
        for def in registry::in_section(Section::Editor) {
            file.reset(def.key, None);
        }
    });
}

/// How high the preview is on a phone, whatever it is set in: a slider under
/// it stays under the finger that drags it. At a phone's own type it holds
/// the first paragraph and the second one's first line.
const PHONE_PREVIEW_H: f32 = 312.0;

/// The editor section's preview: a heading and two paragraphs (the 0.1
/// client's sample) set in the editor's settings.
fn editor_preview(theme: &Theme, cx: &App) -> AnyElement {
    let p = theme.palette;
    let mut look = crate::workspace::EditorLook::read(cx);
    let in_use = |key| registry::find(key).map(|def| Settings::in_use(def, cx));
    let mut h1 = look.size_of(1);
    if theme.touch() {
        let number = |key| in_use(key).and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
        look.font_size = number(registry::FONT_SIZE);
        look.line_height = number(registry::LINE_HEIGHT);
        look.paragraph_spacing = number(registry::PARAGRAPH_SPACING);
        h1 = (look.font_size * registry::PHONE_HEADINGS[0]).round();
    }
    let custom_family = fonts::resolved_prose_family(cx);
    let justify = in_use(registry::JUSTIFY).and_then(|v| v.as_bool()) == Some(true);
    let apply_face = |el: gpui::Div| match &custom_family {
        Some(fam) => el.font_family(SharedString::from(fam.clone())),
        None => el.font_role(Role::Prose),
    };
    let body = |text: SharedString| {
        apply_face(div())
            .text_size(px(look.font_size))
            .line_height(px(look.font_size * look.line_height))
            .pb(px(look.font_size * look.paragraph_spacing))
            .text_color(p.ink(1).solid())
            .child(format!("{}{text}", "\u{3000}".repeat(look.indent)))
    };
    let mut header = div()
        .pb(px(8.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .child(
            div()
                .font_role(Role::Ui)
                .type_px(theme.scale.caption, theme.scale.line_caption)
                .text_color(p.muted().solid())
                .child(t(cx, keys::settings::editor::PREVIEW)),
        );
    if justify {
        header = header.child(
            div()
                .font_role(Role::Index)
                .type_px(theme.scale.caption, theme.scale.line_caption)
                .text_color(p.muted().solid())
                .child(t(cx, keys::settings::editor::JUSTIFY)),
        );
    }
    paper::flat_surface(
        p.page,
        div()
            .id("settings-editor-preview")
            .debug_selector(|| "settings-editor-preview".into())
            .mt(px(4.0))
            .mb(px(14.0))
            .p(px(28.0))
            .w(px(look.page_width))
            .max_w_full()
            .when(theme.touch(), |el| {
                el.h(px(PHONE_PREVIEW_H)).overflow_hidden()
            })
            .rounded(px(radius::SHEET))
            .shadow(paper::sheet_shadow(p))
            .child(header)
            .child(
                apply_face(div())
                    .text_size(px(h1))
                    .line_height(px(h1 * 1.4))
                    .pb(px(look.font_size * look.paragraph_spacing))
                    .text_color(p.ink(1).solid())
                    .child(t(cx, keys::settings::editor::PREVIEW_H1)),
            )
            .child(body(t(cx, keys::settings::editor::PREVIEW_P1)))
            .child(body(t(cx, keys::settings::editor::PREVIEW_P2))),
    )
    .into_any_element()
}

/// Where the work is kept: 本地数据's two opening lines and the note at its
/// end, which tells of the AI services only in an app with the Agent.
fn kept_words(sync: &crate::sync::SyncUiStatus, agent: bool) -> [Key; 3] {
    use keys::{
        phone_settings as on_phone,
        settings::{privacy, sync as k},
    };
    let (title, sub) = if sync.hosted_enabled {
        (k::SYNCED_TITLE, k::SYNCED_SUB)
    } else {
        (k::LOCAL_TITLE, k::LOCAL_SUB)
    };
    let note = match (sync.hosted_build, agent) {
        (true, true) => privacy::NOTE_ACCOUNT,
        (true, false) => on_phone::NOTE_ACCOUNT_NO_AGENT,
        (false, true) => privacy::NOTE_LOCAL,
        (false, false) => on_phone::NOTE_LOCAL_NO_AGENT,
    };
    [title, sub, note]
}

/// 本地数据's opening: whether everything is on this device alone or in an
/// account as well.
fn local_intro(theme: &Theme, cx: &App) -> AnyElement {
    let (p, s) = (theme.palette, theme.scale);
    let [title, sub, _] = kept_words(&crate::sync::status(cx), true);
    // On the slip, as far from its edge as a row's words.
    div()
        .pt(px(ROW_PAD_Y))
        .pb(px(8.0))
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .font_role(Role::Structure)
                .weight(weight::BOLD)
                .type_px(s.body + 2.0, s.line_body + 2.0)
                .text_color(p.ink(1).solid())
                .child(t(cx, title)),
        )
        .child(
            div()
                .font_role(Role::Ui)
                .type_px(s.secondary, s.line_body)
                .text_color(p.ink(2).solid())
                .child(t(cx, sub)),
        )
        .into_any_element()
}

/// 关于's opening: the name and the line under it.
fn about_header(theme: &Theme, cx: &App) -> AnyElement {
    let (p, s) = (theme.palette, theme.scale);
    div()
        .pt(px(ROW_PAD_Y))
        .pb(px(8.0))
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(
            div()
                .font_role(Role::Structure)
                .weight(weight::BOLD)
                .type_px(s.heading + 16.0, s.heading + 26.0)
                .text_color(p.ink(1).solid())
                .child(t(cx, keys::settings::about::TITLE)),
        )
        .child(
            div()
                .font_role(Role::Ui)
                .type_px(s.secondary, s.line_body)
                .text_color(p.muted().solid())
                .child(t(cx, keys::settings::about::SUB)),
        )
        .into_any_element()
}

/// On a phone: how far a settings page stands from the window's sides, what
/// it leaves under its last line, and the height of a line of the list.
const PHONE_INSET: f32 = 16.0;
const PHONE_FOOT: f32 = 24.0;
const PHONE_ROW: f32 = 54.0;

/// The content column's widest: one column, centred in what the rail
/// leaves (2026-12-06, 甲 + 纸片).
pub const COLUMN_MAX: f32 = 760.0;
/// The least room the column leaves at each side.
pub const COLUMN_INSET: f32 = 40.0;
/// Above each section's name.
pub const SECTION_GAP: f32 = 26.0;
/// A row's name column, and from it to the control: the same at any
/// window width (a longer name wraps inside the column).
pub const NAME_W: f32 = 200.0;
pub const NAME_GAP: f32 = 24.0;
/// Above and under what a row holds.
pub const ROW_PAD_Y: f32 = 11.0;
/// From a control down to what is under it.
pub const UNDER_GAP: f32 = 5.0;
/// On a phone, how much of a line is its words' before a control may stand
/// beside them: a button that leaves them less, in this language and on this
/// phone, goes under them.
const WORDS: f32 = 0.6;
/// A description's widest, in ems of its own size: about 46 figures
/// (`46ch`).
const DESCRIPTION_EMS: f32 = 23.0;
/// The face picker under 创作内容字体.
const FONT_DETAIL_MAX: f32 = 360.0;

/// One row on a section's slip (2026-12-06, 甲, the entry page's field
/// row): the name in a column [`NAME_W`] wide, the control [`NAME_GAP`]
/// after it, then what goes under the control and the description. A
/// wide row has its name above and the rest the slip's width under it.
pub(crate) struct Row {
    id: String,
    label: SharedString,
    control: AnyElement,
    pub description: Option<SharedString>,
    /// Under the control, above the description: the face picker, the
    /// release notes, what recording a shortcut says.
    pub under: Vec<AnyElement>,
    pub wide: bool,
    /// On a phone, a control that stands at the line's end (a switch, a
    /// button), its words left of it, or under them when it leaves them less
    /// than [`WORDS`] of the line; any other goes under the name.
    pub beside: bool,
    /// On a phone, what a press anywhere on it does: it opens something, and
    /// a chevron stands where its button would.
    go: Option<Press>,
    /// The hairline above it, when it comes right after another row.
    pub rule: bool,
}

impl Row {
    pub fn new(id: &str, label: SharedString, control: AnyElement) -> Self {
        Row {
            id: id.to_owned(),
            label,
            control,
            description: None,
            under: Vec::new(),
            wide: false,
            beside: false,
            go: None,
            rule: false,
        }
    }

    pub fn render(self, theme: &Theme) -> AnyElement {
        let p = theme.palette;
        let s = theme.scale;
        let id = self.id;
        let go = self.go;
        let label = self.label.clone();
        let row_selector = format!("settings-row-{id}");
        let name_selector = format!("settings-row-{id}-name");
        let control_selector = format!("settings-row-{id}-control");
        let description_selector = format!("settings-row-{id}-description");
        let name = div()
            .debug_selector(move || name_selector)
            .min_w_0()
            .font_role(Role::Ui)
            .type_px(s.body, s.line_body)
            .text_color(p.ink(1).solid())
            .child(self.label);
        // As tall as a control at the least, so a name and a switch or a
        // button sit on one line; no wider than the column, so a line of
        // words (the version) wraps on the slip instead of running off it.
        let control = div()
            .debug_selector(move || control_selector)
            .min_h(px(s.control_height))
            .max_w_full()
            .flex()
            .flex_row()
            .items_center()
            .child(self.control);
        let description = self.description.map(|d| {
            div()
                .debug_selector(move || description_selector)
                .max_w(px(DESCRIPTION_EMS * s.caption))
                .font_role(Role::Ui)
                .type_px(s.caption, s.line_caption)
                .text_color(p.muted().solid())
                .child(d)
        });
        let rule = self.rule;
        let el = div()
            .id(ElementId::Name(format!("row-{id}").into()))
            .debug_selector(move || row_selector)
            .py(px(theme.density.page().row_pad_y))
            .when(rule, |el| {
                el.border_t(px(surface::HAIRLINE))
                    .border_color(p.subtle_hairline())
            });
        if theme.touch() && self.beside {
            return el
                .when_some(go, |el, go| {
                    el.role(gpui::Role::Button)
                        .aria_label(label)
                        .cursor_pointer()
                        .on_click(move |_, window, cx| go(window, cx))
                })
                .child(beside_or_under(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(name)
                        .children(description)
                        .children(self.under),
                    control,
                    16.0,
                ))
                .into_any_element();
        }
        let value = div()
            .min_w_0()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(UNDER_GAP))
            .child(control)
            .children(self.under)
            .children(description);
        if self.wide || theme.touch() {
            el.flex()
                .flex_col()
                .gap(px(4.0))
                .child(name)
                .child(value)
                .into_any_element()
        } else {
            el.flex()
                .flex_row()
                .items_start()
                .gap(px(NAME_GAP))
                .child(
                    div()
                        .flex_none()
                        .w(px(NAME_W))
                        .pt(px(((s.control_height - s.line_body) / 2.0).max(0.0)))
                        .flex()
                        .flex_row()
                        .child(name),
                )
                .child(value.flex_1())
                .into_any_element()
        }
    }
}

/// On a phone, a line's words with the control that acts on them: the words
/// ask for [`WORDS`] of the line and take all that is left, and a control too
/// wide to stand beside that goes under them, at the line's start.
pub fn beside_or_under(words: gpui::Div, control: impl IntoElement, gap: f32) -> gpui::Div {
    div()
        .w_full()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_x(px(gap))
        .gap_y(px(UNDER_GAP))
        .child(
            words
                .flex_grow(1.0)
                .flex_shrink(1.0)
                .flex_basis(relative(WORDS))
                .min_w_0(),
        )
        .child(div().flex_none().max_w_full().child(control))
}

/// A row with its name, description and control, no hairline above it.
pub(crate) fn row(
    id: &str,
    label: SharedString,
    description: Option<SharedString>,
    control: AnyElement,
    theme: &Theme,
) -> AnyElement {
    let mut row = Row::new(id, label, control);
    row.description = description;
    row.render(theme)
}

/// What goes on one section's slip. A hairline goes between two rows
/// that follow each other, not after a heading or under the slip's edge.
/// Rows a module draws whole keep their own spacing among themselves (the
/// four model connections, then 本地模型 after the hairline its module
/// draws): the slip rules them off only from the rows around them.
#[derive(Default)]
struct Slip {
    items: Vec<AnyElement>,
    last: Last,
}

#[derive(Default, PartialEq)]
enum Last {
    #[default]
    Other,
    Row,
    Whole,
}

impl Slip {
    fn row(&mut self, mut row: Row, theme: &Theme) {
        row.rule = self.last != Last::Other;
        self.items.push(row.render(theme));
        self.last = Last::Row;
    }

    /// A row a module draws whole (the model connections, Agent usage).
    fn whole(&mut self, el: AnyElement, theme: &Theme) {
        let p = theme.palette;
        self.items.push(
            div()
                .w_full()
                .when(self.last == Last::Row, |d| {
                    d.border_t(px(surface::HAIRLINE))
                        .border_color(p.subtle_hairline())
                })
                .child(el)
                .into_any_element(),
        );
        self.last = Last::Whole;
    }

    fn heading(&mut self, text: SharedString, theme: &Theme) {
        self.heading_with(text, None, theme);
    }

    /// A heading, with something to do at the end of its line.
    fn heading_with(&mut self, text: SharedString, act: Option<AnyElement>, theme: &Theme) {
        let heading = sub_heading(text, theme);
        self.items.push(match act {
            Some(act) => div()
                .flex()
                .flex_row()
                .items_end()
                .child(heading.flex_1().min_w_0())
                // It takes no room of its own: what is under the line stays
                // where it is when this comes or goes.
                .child(
                    div()
                        .flex_none()
                        .relative()
                        .child(div().absolute().right_0().bottom_0().child(act)),
                )
                .into_any_element(),
            None => heading.into_any_element(),
        });
        self.last = Last::Other;
    }

    /// Anything else (the editor's preview, an introduction, a note).
    fn other(&mut self, el: AnyElement) {
        self.items.push(el);
        self.last = Last::Other;
    }

    /// The slip itself: the entry page's paper, its hairline and corner.
    /// Nothing on it, no slip.
    fn paper(self, slug: &str, theme: &Theme) -> Option<AnyElement> {
        if self.items.is_empty() {
            return None;
        }
        let p = theme.palette;
        let page = theme.density.page();
        let selector = format!("settings-slip-{slug}");
        Some(
            glass::surface(
                Ground::flat(p.paper),
                paper::slip_box(ElementId::Name(selector.clone().into()), p)
                    .debug_selector(move || selector)
                    .gap(px(0.0))
                    .pt(px(page.slip_pad_top))
                    .pb(px(page.slip_pad_top + 2.0))
                    .px(px(page.slip_pad_x))
                    .children(self.items),
            )
            .into_any_element(),
        )
    }
}

fn set(key: &'static str, value: Value, cx: &mut App) {
    let result = Settings::update(cx, |file| file.set(key, value, None));
    if let Err(error) = result {
        log::warn!("setting {key} refused: {error:?}");
    }
}

/// The decimals a number shows for its grain: 0.02 and 0.05 two, 1 and 10
/// none.
pub fn decimals(step: f64) -> u32 {
    let mut d = 0;
    let mut x = step.abs();
    while d < 4 && (x - x.round()).abs() > 1e-9 {
        x *= 10.0;
        d += 1;
    }
    d
}

/// The control a setting's kind calls for.
/// How wide a control may be on its row's slip.
fn control_room(window: &Window, cx: &App) -> f32 {
    let width = f32::from(window.viewport_size().width);
    if touch::is_phone(cx) {
        width - 2.0 * (PHONE_INSET + paper::PHONE_SLIP_PAD_X)
    } else {
        let column = (width - m::WIDTH_STANDARD - 2.0 * COLUMN_INSET).min(COLUMN_MAX);
        column - 2.0 * paper::SLIP_PAD_X - NAME_W - NAME_GAP
    }
}

fn control(def: &'static SettingDef, window: &mut Window, cx: &mut App) -> AnyElement {
    let file = Settings::read(cx);
    let key = def.key;
    match def.kind {
        Kind::Module(_) | Kind::Text { .. } => div().into_any_element(),
        Kind::OptionalColor => {
            let theme = Theme::of(window, cx);
            let stored = file.str(key);
            let current = stored
                .as_deref()
                .and_then(color::parse_hex)
                .unwrap_or(theme.palette.accent);
            let mut row = div().flex().flex_row().items_center().gap(px(8.0)).child(
                ColorSwatch::new(SharedString::from(format!("color-{key}")), current)
                    .show_value()
                    .label(t(cx, def.label))
                    .on_pick(move |rgb, _, cx| {
                        set(key, Value::from(color::hex(rgb)), cx);
                    }),
            );
            if stored.is_some() {
                row = row.child(
                    Button::new(
                        SharedString::from(format!("color-reset-{key}")),
                        t(cx, keys::settings::appearance::ACCENT_RESET),
                    )
                    .text()
                    .small()
                    .on_click(move |_, _, cx| {
                        Settings::update(cx, |f| f.reset(key, None));
                    }),
                );
            }
            row.into_any_element()
        }
        Kind::ColorMap(defaults) => {
            let theme = Theme::of(window, cx);
            let p = theme.palette;
            let s = theme.scale;
            let current_map = file.get(key).as_object().cloned().unwrap_or_default();
            let changed = file.is_changed(def, None);
            let mut grid = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(10.0));
            for (kind_key, default_hex) in defaults {
                let kind_label = match *kind_key {
                    "element" => t(cx, keys::settings::editor::ENTITY_LINK_KIND_ELEMENT),
                    "chapter" => t(cx, keys::settings::editor::ENTITY_LINK_KIND_CHAPTER),
                    "drift" => t(cx, keys::settings::editor::ENTITY_LINK_KIND_DRIFT),
                    "patch" => t(cx, keys::settings::editor::ENTITY_LINK_KIND_PATCH),
                    "category" => t(cx, keys::settings::editor::ENTITY_LINK_KIND_CATEGORY),
                    "storyline" => t(cx, keys::settings::editor::ENTITY_LINK_KIND_STORYLINE),
                    other => SharedString::from(other.to_owned()),
                };
                let hex = current_map
                    .get(*kind_key)
                    .and_then(Value::as_str)
                    .unwrap_or(default_hex);
                let rgb = color::parse_hex(hex).unwrap_or(p.accent);
                let kind_key_owned = (*kind_key).to_owned();
                grid = grid.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            ColorSwatch::new(
                                SharedString::from(format!("link-color-{kind_key}")),
                                rgb,
                            )
                            .label(kind_label.clone())
                            .on_pick(move |picked, _, cx| {
                                let mut map = Settings::read(cx)
                                    .get(key)
                                    .as_object()
                                    .cloned()
                                    .unwrap_or_default();
                                map.insert(kind_key_owned.clone(), Value::from(color::hex(picked)));
                                set(key, Value::Object(map), cx);
                            }),
                        )
                        .child(
                            div()
                                .font_role(Role::Ui)
                                .type_px(s.caption, s.line_caption)
                                .text_color(p.ink(2).solid())
                                .child(kind_label),
                        ),
                );
            }
            if changed {
                grid = grid.child(
                    Button::new(
                        "link-kind-colors-reset",
                        t(cx, keys::settings::appearance::ACCENT_RESET),
                    )
                    .text()
                    .small()
                    .on_click(move |_, _, cx| {
                        Settings::update(cx, |f| f.reset(key, None));
                    }),
                );
            }
            grid.into_any_element()
        }
        Kind::Switch => {
            let on = Settings::in_use(def, cx).as_bool() == Some(true);
            Switch::new(key, on)
                .label(t(cx, def.label))
                .on_change(move |on, _, cx| set(key, Value::Bool(on), cx))
                .into_any_element()
        }
        Kind::Choice(options) => {
            let value = file.str(key).unwrap_or_default();
            let phone = touch::is_phone(cx);
            let options: Vec<&'static registry::Opt> = options
                .iter()
                .filter(|o| !(phone && option_off_the_phone(key, o.value)))
                .collect();
            // Picked on a computer and not offered here: none of them is on.
            let elsewhere = phone && option_off_the_phone(key, &value);
            let index = match options.iter().position(|o| o.value == value) {
                Some(index) => index,
                None if elsewhere => options.len(),
                None => 0,
            };
            let labels: Vec<SharedString> = options.iter().map(|o| t(cx, o.label)).collect();
            // Side by side while the row has the room for them.
            let few = options.len() <= 4
                && Segmented::width_of(&labels, window, cx) <= control_room(window, cx);
            let pick = move |i: usize, _: &mut Window, cx: &mut App| {
                set(key, Value::from(options[i].value), cx)
            };
            if few {
                Segmented::new(key, labels, index)
                    .named(t(cx, def.label))
                    .on_change(pick)
                    .into_any_element()
            } else {
                let choices = labels
                    .into_iter()
                    .map(|l| Choice::new(Icon::Zi, l))
                    .collect();
                Select::new(key, choices, index)
                    .named(t(cx, def.label))
                    .on_change(pick)
                    .into_any_element()
            }
        }
        Kind::Locale => {
            let choices = super::language_names(cx)
                .into_iter()
                .map(|name| Choice::new(Icon::Wen, name))
                .collect();
            Select::new(key, choices, super::language_index(cx))
                .named(t(cx, def.label))
                .nothing_found(t(cx, keys::global_search::NO_RESULTS))
                .on_change(|i, _, cx| super::choose_language(i, cx))
                .into_any_element()
        }
        Kind::Number {
            min,
            max,
            step,
            unit,
        } => {
            // The slider and the number beside it: one value, one callback
            // (the 0.1 client's GlassRange with its field).
            let value = Settings::in_use(def, cx).as_f64().unwrap_or(0.0);
            let label = t(cx, def.label);
            let pick = move |v: f64, _: &mut Window, cx: &mut App| set(key, Value::from(v), cx);
            let mut field =
                NumberField::new(SharedString::from(format!("{key}-field")), value, min, max)
                    .decimals(decimals(step))
                    .label(label.clone())
                    .on_change(pick);
            if !unit.is_empty() {
                field = field.unit(unit);
            }
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .child(
                    Range::new(SharedString::from(format!("{key}-range")), value, min, max)
                        .step(step)
                        .label(label)
                        .on_change(pick),
                )
                .child(field)
                .into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dr_i18n::{I18n, Locale, Platform};

    fn zh() -> I18n {
        I18n::new(Locale::ZhCn, Platform::Mac)
    }

    /// SET-048: signed in and syncing, 本地数据 said the work was on this
    /// device alone and no service was ever contacted.
    #[test]
    fn where_the_work_is_follows_the_account() {
        use crate::sync::SyncUiStatus;
        use keys::settings::{privacy, sync};
        let local = SyncUiStatus::default();
        assert_eq!(
            kept_words(&local, true),
            [sync::LOCAL_TITLE, sync::LOCAL_SUB, privacy::NOTE_LOCAL]
        );
        let signed_out = SyncUiStatus {
            hosted_build: true,
            ..local.clone()
        };
        assert_eq!(
            kept_words(&signed_out, true),
            [sync::LOCAL_TITLE, sync::LOCAL_SUB, privacy::NOTE_ACCOUNT]
        );
        let signed_in = SyncUiStatus {
            hosted_enabled: true,
            ..signed_out
        };
        assert_eq!(
            kept_words(&signed_in, true),
            [sync::SYNCED_TITLE, sync::SYNCED_SUB, privacy::NOTE_ACCOUNT]
        );
    }

    #[test]
    fn search_finds_the_rows_that_are_not_settings() {
        let s = zh();
        // Nothing typed: every section, whole.
        let all = search("", &s);
        assert_eq!(all.len(), Section::ALL.len());
        assert!(all.iter().all(|(_, only)| only.is_none()));
        // A link of 关于 by its name.
        assert_eq!(
            search("许可证", &s),
            vec![(Section::About, Some(vec!["about.license"]))]
        );
        // 本地数据: the crash-report switch and the diagnostics summary; 关于:
        // 提交反馈, which can attach the summary.
        assert_eq!(
            search("诊断", &s),
            vec![
                (
                    Section::LocalData,
                    Some(vec![registry::CRASH_REPORTS, "local.diagnostics"])
                ),
                (Section::About, Some(vec!["about.feedback"])),
            ]
        );
        // A section by its own name: all of it.
        assert_eq!(search("关于", &s), vec![(Section::About, None)]);
        // Nothing matching shows nothing.
        assert!(search("zzzz", &s).is_empty());
    }

    #[test]
    fn every_info_row_has_its_words_and_sits_in_a_section() {
        let s = zh();
        for row in registry::INFO_ROWS {
            assert!(!s.t(row.label).is_empty(), "{}", row.id);
            assert!(Section::ALL.contains(&row.section));
        }
        let ids: std::collections::HashSet<_> = registry::INFO_ROWS.iter().map(|r| r.id).collect();
        assert_eq!(ids.len(), registry::INFO_ROWS.len(), "ids are unique");
    }

    /// What a phone shows of the editor's settings speaks of no key and no
    /// pointer it does not have, in every language; a window's says what it
    /// always said.
    #[test]
    fn a_phones_editor_rows_name_no_key_and_no_pointer() {
        // A key's name is a word of its own: "Escritura" names no Esc.
        let keys = ["Tab", "Esc", "Échap", "Shift", "Umschalt"];
        let pointer = [
            "Hover",
            "hover",
            "悬停",
            "游標停留",
            "ホバー",
            "マウス",
            "クリック",
            "마우스",
            "클릭",
            "pasar el cursor",
            "clic",
            "Darüberfahren",
            "Klick",
            "survol",
            "mouse",
            "clique",
        ];
        let named = |text: &str| {
            let latin = |c: char| c.is_alphabetic() && c < '\u{250}';
            let key = text.split(|c| !latin(c)).find(|word| keys.contains(word));
            key.or_else(|| pointer.into_iter().find(|word| text.contains(word)))
                .map(str::to_owned)
        };
        let words = |strings: &I18n, def: &SettingDef, phone: bool| {
            let mut words = vec![strings.t(def.label).to_owned()];
            words.extend(description(def, phone).map(|key| strings.t(key).to_owned()));
            if let Kind::Choice(options) = def.kind {
                words.extend(
                    options
                        .iter()
                        .filter(|o| !(phone && option_off_the_phone(def.key, o.value)))
                        .map(|o| strings.t(o.label).to_owned()),
                );
            }
            words
        };
        for locale in Locale::ALL {
            let strings = I18n::new(locale, Platform::Mac);
            for def in registry::in_section(Section::Editor) {
                assert_eq!(description(def, false), def.description, "{}", def.key);
                if off_the_phone(def.key) {
                    continue;
                }
                for text in words(&strings, def, true) {
                    assert_eq!(named(&text), None, "{locale:?} {}: {text:?}", def.key);
                }
                // Said another way there because the window's words name one.
                if description(def, true) != def.description {
                    let text = def.description.map(|key| strings.t(key)).unwrap_or("");
                    assert!(named(text).is_some(), "{locale:?} {}: {text:?}", def.key);
                }
            }
        }
    }
}
