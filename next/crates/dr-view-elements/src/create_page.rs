//! The 「新建」 page (r1204, the author's whole-window prototype 甲,
//! 「先建后选」, taken 2026-12-03 with every recommendation): the dock's `+`
//! and ⌘N open it, on the desk, taking no pill. Two blocks, 「新建条目」 and
//! 「新建模板」, and under them where the new entry will live.
//!
//! - 「新建条目」 makes 「未命名条目」 at once, with the default template of
//!   where it lives, and opens it kept with its title selected; the entry
//!   is [fresh](dr_shell::v3::fresh), so its page shows the row of
//!   templates under the title ([`crate::template_row`]). The left column
//!   goes to the Tab of where it lives.
//!   ↵ does it too, once a visit, while nothing else has the keyboard.
//! - 「新建模板」 is the left column's: an 「未命名模板」 pill, its editor.
//! - Where it lives starts, on each visit, at the level the left column's
//!   selected Tab is on (the outermost for 「全部」), as the column's own
//!   「新建条目」 did; a menu beside it lists the outermost and every entry
//!   whose 「层级」 is on, in the tree's order.
use dr_i18n::keys;
use dr_shell::{
    Workspace,
    book::Book,
    pages::PageViewHost,
    strings::{t, tf},
    v3::{entry_target, tabs},
};
use dr_ui::{
    Theme,
    components::{
        Menu, MenuItem, RowIcon,
        overlay::{self, Layer, Place},
        scroll_y,
    },
    fonts::Role,
    glass::{self, Kind as GlassKind, Mode, Spec, Tone},
    sand::{self, Icon, Kind},
    style::DrStyled,
    tokens::radius,
    touch,
};
use dr_workspace::commands::v3::types::{ProjectTab, TabMount};
use gpui::{prelude::*, *};
use serde_json::json;

pub fn register(cx: &mut App) {
    dr_shell::pages::set_v3_create(cx, |ws, window, cx| {
        cx.new(|cx| CreatePage::new(ws, window, cx)).into()
    });
}

/// The page's debug selectors (tests).
pub const NEW_ENTRY: &str = "v5-new-page-entry";
pub const NEW_TEMPLATE: &str = "v5-new-page-template";
pub const LIVES_IN: &str = "v5-new-page-lives-in";
/// A row of the where-it-lives menu: `…-root` or `…-<entry id>`.
pub const LIVES_IN_ROW: &str = "v5-new-page-lives-in-row";

pub struct CreatePage {
    ws: WeakEntity<Workspace>,
    /// Where the new entry lives, as chosen on one visit of the page (the
    /// visit's number, the level; `None` the outermost). A later visit
    /// starts from the left column again (the prototype's `+`).
    chosen: Option<(u64, Option<String>)>,
    menu: bool,
    /// The visit ↵ made an entry on: pressed again before the entry opens, it
    /// makes no second one.
    entered: Option<u64>,
    _watch: Option<Subscription>,
    _enter: Subscription,
}

impl CreatePage {
    pub fn new(ws: WeakEntity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let watch = ws
            .upgrade()
            .map(|ws| cx.observe(&ws, |_, _, cx| cx.notify()));
        // Nothing on the page is typed in, and the workspace itself has the
        // keyboard: what it did not take comes here.
        let of = window.window_handle();
        let enter = cx.observe_keystrokes(move |this: &mut Self, event, window, cx| {
            if window.window_handle() == of {
                this.on_keystroke(&event.keystroke, window, cx);
            }
        });
        CreatePage {
            ws,
            chosen: None,
            menu: false,
            entered: None,
            _watch: watch,
            _enter: enter,
        }
    }

    /// Whether the 「新建」 page is the page in front. While the page opened
    /// from it comes in over it (the page turn's 180 ms), it is still drawn
    /// whole underneath and still under the pointer: a press there, meant
    /// for the page coming in, is not one of its own.
    fn in_front(&self, cx: &App) -> bool {
        self.ws
            .upgrade()
            .is_some_and(|ws| ws.read(cx).nav.creating())
    }

    fn host(&self, cx: &App) -> Option<PageViewHost> {
        let ws = self.ws.upgrade()?;
        let ws = ws.read(cx);
        ws.book.v3()?;
        Some(PageViewHost {
            workspace: self.ws.clone(),
            library: ws.library.clone()?,
            book_id: ws.book_id.clone(),
            book: ws.book.clone(),
        })
    }

    /// Where the author chose on this visit that an entry lives (the
    /// outermost: `Some(None)`).
    fn chosen(&self, cx: &App) -> Option<Option<String>> {
        let ws = self.ws.upgrade()?;
        let ws = ws.read(cx);
        let visit = ws.nav.visit();
        self.chosen
            .as_ref()
            .filter(|(at, _)| *at == visit)
            .map(|(_, home)| home.clone())
            .filter(|home| home.as_deref().is_none_or(|id| is_level(&ws.book, id)))
    }

    /// Where an entry made now lives: chosen on this visit, else where the
    /// left column's selected Tab is (`None`: the outermost).
    pub fn home(&self, cx: &App) -> Option<String> {
        match self.chosen(cx) {
            Some(home) => home,
            None => self
                .ws
                .upgrade()?
                .read(cx)
                .v3_sidebar
                .as_ref()
                .and_then(|sidebar| sidebar.read(cx).new_entry_home()),
        }
    }

    /// ↵, while the page is in front and nothing on it or over it has the
    /// keyboard.
    fn on_keystroke(&mut self, key: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        if key.key != "enter" || key.modifiers.modified() || self.menu || !self.in_front(cx) {
            return;
        }
        let Some(ws) = self.ws.upgrade() else {
            return;
        };
        let visit = ws.read(cx).nav.visit();
        if self.entered != Some(visit) && ws.focus_handle(cx).is_focused(window) {
            self.entered = Some(visit);
            self.create_entry(cx);
        }
    }

    fn choose(&mut self, home: Option<String>, cx: &mut Context<Self>) {
        let visit = self.ws.upgrade().map_or(0, |ws| ws.read(cx).nav.visit());
        self.chosen = Some((visit, home));
        self.entered = None;
        self.menu = false;
        cx.notify();
    }

    /// 「新建条目」: 「未命名条目」 where it lives, with that level's default
    /// template; opened kept, its title selected, its template row showing.
    pub fn create_entry(&mut self, cx: &mut Context<Self>) {
        let Some(host) = self.host(cx) else {
            return;
        };
        let Some(v) = host.book.v3() else {
            return;
        };
        let parent = self.home(cx);
        let unplaced = parent.is_none() && self.chosen(cx).is_none();
        let template = parent
            .as_deref()
            .and_then(|pid| v.levels.get(pid))
            .and_then(|lvl| lvl.settings.default_template.clone())
            .filter(|tid| v.template(tid).is_some());
        let title = t(cx, keys::k4_book::UNTITLED_ENTRY).to_string();
        let mut input = json!({ "title": title, "parent": parent });
        if let Some(tid) = template {
            input["template"] = json!(tid);
        }
        self.menu = false;
        let opener = host.clone();
        // A refused write (where it lives cannot hold entries) says so in a
        // notice, as the column's 「新建条目」 did.
        tabs::write(
            &host,
            "entry.create",
            input,
            move |out, cx| {
                let Some(id) = out["id"].as_str() else {
                    return;
                };
                let Some(target) = entry_target(id) else {
                    return;
                };
                dr_shell::v3::fresh::mark(id, unplaced, cx);
                show_home(&opener, parent.as_deref(), cx);
                crate::menu::v3::open_when_visible(opener, target, cx);
            },
            cx,
        );
    }

    /// 「新建模板」: as the left column's (an 「未命名模板」 pill, its editor).
    pub fn create_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = false;
        if let Some(host) = self.host(cx) {
            dr_shell::v3::create_template(host, window, cx);
        }
    }
}

/// The left column goes to where an entry just made lives (the prototype's
/// `openMade`).
pub(crate) fn show_home(host: &PageViewHost, home: Option<&str>, cx: &mut App) {
    let sidebar = host
        .workspace
        .upgrade()
        .and_then(|ws| ws.read(cx).v3_sidebar.clone());
    if let Some(sidebar) = sidebar {
        sidebar.update(cx, |s, cx| {
            if let Some(tab) = tab_for(&host.book, &s.tabs(), home) {
                s.select(&tab, cx);
            }
        });
    }
}

/// The left column's Tab for where an entry lives: the Tab on that level,
/// or on the nearest level above it that has one, else the Tab on the root
/// (「全部」).
fn tab_for(book: &Book, tabs: &[ProjectTab], home: Option<&str>) -> Option<String> {
    let v = book.v3()?;
    let mut at = home.map(str::to_owned);
    while let Some(id) = at {
        let on = tabs
            .iter()
            .find(|tab| matches!(&tab.mount, TabMount::Entry { entry } if *entry == id));
        if let Some(tab) = on {
            return Some(tab.id.clone());
        }
        at = v.entry(&id).and_then(|e| e.parent.clone());
    }
    tabs.iter()
        .find(|tab| tab.mount == TabMount::Root)
        .map(|tab| tab.id.clone())
}

fn is_level(book: &Book, id: &str) -> bool {
    book.v3()
        .and_then(|v| v.entry(id))
        .is_some_and(|entry| entry.level)
}

/// 「住在「…」」, as the entry page's rows say where an entry lives.
fn lives_in(book: &Book, home: Option<&str>, cx: &App) -> SharedString {
    match home.and_then(|id| book.v3().and_then(|v| v.entry(id))) {
        Some(entry) => tf(cx, keys::v3_shell::LIVES_IN, &[("name", &entry.title)]),
        None => t(cx, keys::v3_shell::LIVES_OUTERMOST),
    }
}

impl Render for CreatePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let s = theme.scale;
        let book = self
            .ws
            .upgrade()
            .map(|ws| ws.read(cx).book.clone())
            .unwrap_or_default();
        let home = self.home(cx);
        let block = |id: &'static str,
                     icon: Icon,
                     label: SharedString,
                     enabled: bool,
                     window: &mut Window,
                     cx: &mut App| {
            glass::glass_box(
                id,
                GlassKind::Rest,
                Mode {
                    disabled: !enabled,
                    ..Mode::default()
                },
                false,
                Spec::new(Tone::Clear, radius::SM),
                window,
                cx,
            )
            .debug_selector(move || id.to_string())
            .role(gpui::Role::Button)
            .aria_label(label.clone())
            .flex_1()
            .min_w_0()
            .min_h(px(150.0))
            .px(px(20.0))
            .py(px(18.0))
            .rounded(px(radius::SM))
            .flex()
            .flex_col()
            .justify_between()
            .items_start()
            .when(enabled, |el| el.cursor_pointer())
            .child(sand::icon(icon, 26.0, p.ink(2).solid()))
            .child(
                div()
                    .font_role(Role::Structure)
                    .type_px(s.emphasis + 4.0, s.emphasis + 11.0)
                    .text_color(p.ink(1).solid())
                    .child(label),
            )
        };
        let entry = block(
            NEW_ENTRY,
            Icon::FileText,
            t(cx, keys::shell_ui::NEW_ENTRY_PLAIN),
            true,
            window,
            cx,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            if this.in_front(cx) {
                this.create_entry(cx);
            }
        }));
        let show_template = dr_shell::v3::custom_templates_enabled(cx);
        let can_template = show_template && dr_shell::v3::has_template_creator(cx);
        let template = show_template.then(|| {
            block(
                NEW_TEMPLATE,
                Icon::MovableType,
                t(cx, keys::v3_shell::NEW_TEMPLATE),
                can_template,
                window,
                cx,
            )
            .when(can_template, |el| {
                el.on_click(cx.listener(|this, _, window, cx| {
                    if this.in_front(cx) {
                        this.create_template(window, cx);
                    }
                }))
            })
        });
        // Where it lives: a glass button and the menu under it.
        let bounds = overlay::use_bounds("v5-new-page-lives-in-bounds", window, cx);
        let trigger = glass::glass_box(
            LIVES_IN,
            GlassKind::Rest,
            Mode::default(),
            self.menu,
            Spec::new(Tone::Clear, radius::SM),
            window,
            cx,
        )
        .debug_selector(|| LIVES_IN.to_string())
        .role(gpui::Role::Button)
        .aria_label(lives_in(&book, home.as_deref(), cx))
        .h(px(s.control_height))
        .px(px(10.0))
        .rounded(px(radius::SM))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .cursor_pointer()
        .font_role(Role::Ui)
        .type_px(s.body, s.control_height)
        .text_color(p.ink(2).solid())
        .child(overlay::probe(bounds.clone()))
        .child(lives_in(&book, home.as_deref(), cx))
        .child(sand::icon(Icon::ChevronDown, 11.0, p.ink(3).solid()))
        .on_click(cx.listener(|this, _, _, cx| {
            if this.in_front(cx) {
                this.menu = !this.menu;
                cx.notify();
            }
        }));
        let menu = self.menu.then(|| {
            let place = match *bounds.read(cx) {
                Some(rect) => Place::below(rect, 6.0),
                None => Place::Point(window.mouse_position()),
            };
            let mut menu = Menu::new("v5-new-page-lives-in-menu").exactly(220.0);
            let row = |id: SharedString,
                       icon: RowIcon,
                       label: SharedString,
                       depth: usize,
                       checked: bool,
                       choice: Option<String>,
                       cx: &mut Context<Self>| {
                div().pl(px(depth as f32 * 16.0)).child(
                    MenuItem::new(id, icon, label).checked(checked).on_click(
                        cx.listener(move |this, _, _, cx| this.choose(choice.clone(), cx)),
                    ),
                )
            };
            menu = menu.child(row(
                format!("{LIVES_IN_ROW}-root").into(),
                RowIcon::Mark(Kind::All, None),
                t(cx, keys::v3_shell::OUTERMOST),
                0,
                home.is_none(),
                None,
                cx,
            ));
            for (id, depth) in book.v3().map(|v| v.level_tree()).unwrap_or_default() {
                let Some(target) = entry_target(&id) else {
                    continue;
                };
                let (mark, color) = book.mark(&target);
                let title = book
                    .v3()
                    .and_then(|v| v.entry(&id))
                    .map(|e| SharedString::from(e.title.clone()))
                    .unwrap_or_default();
                menu = menu.child(row(
                    format!("{LIVES_IN_ROW}-{id}").into(),
                    RowIcon::Mark(mark, color),
                    title,
                    depth,
                    home.as_deref() == Some(id.as_str()),
                    Some(id.clone()),
                    cx,
                ));
            }
            let close = cx.listener(|this, _: &(), _, cx| {
                this.menu = false;
                cx.notify();
            });
            let escape = overlay::escape("v5-new-page-lives-in-esc", window, cx, close);
            overlay::float(
                place,
                Layer::Popover,
                div()
                    .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                        this.menu = false;
                        cx.notify();
                    }))
                    .child(escape)
                    .child(menu),
            )
        });
        // A phone's paper goes under the status bar and the foot row, and to
        // the window's sides; × is in its corner.
        let (head, foot, side) = match touch::is_phone(cx) {
            true => (touch::head(cx) + 64.0, touch::foot(cx) + 24.0, 22.0),
            false => (96.0, 120.0, 0.0),
        };
        scroll_y("v5-new-page")
            .size_full()
            .child(
                div()
                    .w(px(576.0))
                    .max_w(relative(1.0))
                    .mx_auto()
                    .pt(px(head))
                    .pb(px(foot))
                    .px(px(side))
                    .flex()
                    .flex_col()
                    .gap(px(22.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(14.0))
                            .child(entry)
                            .children(template),
                    )
                    .child(div().flex().flex_row().child(trigger)),
            )
            .children(menu)
    }
}
