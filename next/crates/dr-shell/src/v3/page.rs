//! An entry's page (`kernel-v5.md` §8, §16 「条目页」): one head (its mark
//! and its title, both editable, the template's name under them), what is
//! drawn under the head for some entries (a lane's colour), its modules in
//! its template's order, and two blocks whose switches are their heads:
//! 「下面的条目」 (`层级`: what lives under it) and 「挂在这里的条目」
//! (`收别处的条目`: what is attached to it). A block whose switch is off is
//! its head alone. Renderers own editing; the page owns the order and the
//! lifetime of each part.
pub use super::level_switch::{
    SwitchInspection, TurnOffLevelDialog, inspect_level_switch, toggle_level,
};
use super::{
    DisplaySurface, EntryHost, LevelHost, ModuleHost, Rendered,
    card::EntryAction,
    level_switch::{host_still_valid, toast_failed, toast_save_failed},
};
use crate::{
    book::Book,
    nav::{Lines, Open, Target},
    pages::{PageMenuHost, PageViewHost},
    strings::{t, tf},
};
use dr_i18n::keys;
use dr_ui::{
    Theme,
    components::{
        Button, Switch,
        menu::RowIcon,
        paper, scroll_y,
        select::{Choice, Select},
    },
    fonts::Role as FontRole,
    sand::{self, Icon, KindMark},
    style::DrStyled,
    tokens::color::Rgb,
};
use dr_workspace::{Actor, WritePreconditions, commands::v3::types::ModuleSpec};
use gpui::{prelude::*, *};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

/// The composition state is also the debug bridge's contract. It describes
/// the parts actually mounted by this view, in the same order as the window.
#[derive(Clone, serde::Serialize)]
pub struct Section {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub registered: bool,
    /// A block's display (列表、网格、看板、岛屿) while its switch is on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display: Option<String>,
}

/// The two blocks of an entry page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Block {
    /// 「下面的条目」: what lives under the entry; its switch is `层级`.
    Below,
    /// 「挂在这里的条目」: what is attached to it; its switch is
    /// `收别处的条目`.
    Attached,
}

impl Block {
    /// The page's part that lists the block's entries.
    fn part(self) -> &'static str {
        match self {
            Block::Below => "display",
            Block::Attached => "members",
        }
    }
    /// Its section's kind, and the module kind that places it.
    pub fn kind(self) -> &'static str {
        match self {
            Block::Below => "children",
            Block::Attached => "members",
        }
    }
    fn surface(self) -> DisplaySurface {
        match self {
            Block::Below => DisplaySurface::Page,
            Block::Attached => DisplaySurface::Members,
        }
    }
    fn of(kind: &str) -> Option<Block> {
        match kind {
            "children" => Some(Block::Below),
            "members" => Some(Block::Attached),
            _ => None,
        }
    }
    /// Whether the block's switch is on for `id`.
    pub fn on(self, book: &Book, id: &str) -> bool {
        let Some(v) = book.v3() else {
            return false;
        };
        match self {
            Block::Below => v.entry(id).is_some_and(|e| e.level),
            Block::Attached => v.accepts_members(id),
        }
    }
}

/// What a module lies on, on the desk (r1204, 「纸片一摞」).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Surface {
    /// The raised sheet: a prose module.
    Sheet,
    /// A slip: any other module.
    Slip,
    /// Its own paper: a custom module whose look sets an edge, a ground or
    /// a corner.
    Own,
}

/// The least height of an empty body's sheet: when it is the entry's only
/// module, and when it is one of several. Two and a half times the
/// prototype's 320 and 140 (2026-12-30, the author: 「默认没文字的最低高度都
/// 扩展一下。给个2.5倍吧。」).
pub const SHEET_MIN_ALONE: f32 = 800.0;
pub const SHEET_MIN: f32 = 350.0;
/// The same on a phone, where the page itself is the paper: more would not
/// be seen, and a blank page would be longer than the window and scroll.
pub const PHONE_SHEET_MIN_ALONE: f32 = 320.0;
pub const PHONE_SHEET_MIN: f32 = 140.0;

/// The desk's room above the page's head and under its last row.
pub const DESK_TOP: f32 = 64.0;
pub const DESK_BOTTOM: f32 = 120.0;

/// A phone's page (the phone prototype's `.doc`): the room under the status
/// bar, and over the foot row or the keyboard, so that the last line comes
/// up over the ⋯ button.
pub const PHONE_TOP: f32 = 16.0;
pub const PHONE_BOTTOM: f32 = 78.0;
/// Between what follows what down a phone's page, and a folded module's line
/// (`.fold1`: 44 px high, 14 on 20).
const PHONE_STACK: f32 = 12.0;
const FOLD_LINE: f32 = 44.0;
/// A module's comment button there: a finger's square, its mark at the
/// column's edge.
const PHONE_TOOL: f32 = 40.0;

/// The parts drawn after the page's modules.
const FOOT: &str = "foot-part:";

/// [`EntryPage::papers`].
type Papers = Rc<RefCell<Vec<(Bounds<Pixels>, Rgb)>>>;

pub struct EntryPage {
    full_editor: Option<crate::pages::RunRow>,
    host: PageViewHost,
    target: Target,
    pub focus: FocusHandle,
    scroll: ScrollHandle,
    parts: BTreeMap<String, (String, Rendered)>,
    overlay: Option<gpui::AnyView>,
    pub sections: Vec<Section>,
    pub revealed: Option<Lines>,
    pub synced: bool,
    pending_reveal: bool,
    /// The section a target named (`entry:<id>/<module>`), kept in view while
    /// the page settles (a body loads and grows to its text's height) until
    /// the author scrolls, clicks or types in the page, or a body scrolls it
    /// for them (`author_scrolled`).
    pinned: Option<String>,
    /// Raised by a body that scrolled the page for the author (to its caret,
    /// to a position): the page is theirs again.
    author_scrolled: Rc<std::cell::Cell<bool>>,
    /// The module an open asked for after the page was made (one page per
    /// entry: the page was open under another of the entry's targets). It
    /// is where the page reveals and what takes typing.
    asked: Option<String>,
    /// The scroll's child that is the first section (after the head and
    /// what is drawn under it), at the last render.
    first_section: usize,
    papers: Papers,
    /// A phone's page: the modules before the text that the author opened
    /// from their line ([`Self::folds`]).
    unfolded: BTreeSet<String>,
    _review_focus: Subscription,
    _module_fill: Subscription,
}

/// Where an entry page's parts stand, by its last layout, for the outline
/// rail (`workspace/outline.rs`): px below the top of the page's content,
/// the page unscrolled.
#[derive(Clone, Debug, PartialEq)]
pub struct PageGeometry {
    /// How far the page is scrolled.
    pub scroll: f64,
    /// The height of what the page shows.
    pub view: f64,
    /// The height of the page's content.
    pub total: f64,
    /// Each section's top, as [`EntryPage::sections`]; `None` for one not
    /// laid out yet.
    pub sections: Vec<Option<f64>>,
}
impl EntryPage {
    pub fn new(host: PageViewHost, target: Target, cx: &mut Context<Self>) -> Self {
        let review_focus = cx.observe_global::<crate::ReviewFocus>(|_, cx| cx.notify());
        if !cx.has_global::<crate::workspace::FilledModule>() {
            cx.set_global(crate::workspace::FilledModule::default());
        }
        let module_fill = cx.observe_global::<crate::workspace::FilledModule>(|_, cx| cx.notify());
        Self {
            full_editor: None,
            host,
            target,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            parts: BTreeMap::new(),
            overlay: None,
            sections: Vec::new(),
            revealed: None,
            synced: false,
            pending_reveal: true,
            pinned: None,
            author_scrolled: Rc::default(),
            asked: None,
            first_section: 0,
            papers: Papers::default(),
            unfolded: BTreeSet::new(),
            _review_focus: review_focus,
            _module_fill: module_fill,
        }
    }
    pub fn new_settings(
        host: PageViewHost,
        target: Target,
        full_editor: crate::pages::RunRow,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut page = Self::new(host, target, cx);
        page.full_editor = Some(full_editor);
        page
    }

    pub fn refresh(&mut self, book: Rc<Book>, cx: &mut Context<Self>) {
        self.host.book = book.clone();
        self.synced = false;
        if let Target::Entry { id, .. } = &self.target
            && let Some(v3) = book.v3()
        {
            let id = id.as_str();
            self.parts.retain(|key, (kind, _)| {
                if let Some(block) = [Block::Below, Block::Attached]
                    .into_iter()
                    .find(|b| b.part() == key)
                {
                    return block.on(&book, id)
                        && v3
                            .levels
                            .get(id)
                            .is_some_and(|l| l.settings.display == *kind);
                }
                if key == "settings" {
                    return v3.has_below(id);
                }
                if key == "head" || key.starts_with("head-part:") || key.starts_with(FOOT) {
                    return true;
                }
                v3.template_of(id).is_some_and(|t| {
                    t.modules.iter().any(|m| {
                        Block::of(&m.kind).is_none()
                            && key == &format!("module:{}", m.id)
                            && m.kind == *kind
                    })
                })
            });
        }
        for (_, part) in self.parts.values() {
            if let Some(refresh) = &part.refresh {
                refresh(book.clone(), cx);
            }
        }
        cx.notify();
    }
    pub fn reveal(&mut self, lines: Lines, cx: &mut Context<Self>) {
        self.revealed = Some(lines);
        self.pending_reveal = true;
        cx.notify();
    }
    /// Brings `module`'s section into view, as when the page opens at it:
    /// the entry's page was already open under another of its targets.
    pub fn show_module(&mut self, module: String, cx: &mut Context<Self>) {
        self.unfolded.insert(module.clone());
        self.asked = Some(module.clone());
        self.pinned = Some(module);
        cx.notify();
    }
    /// Reveals `lines` in `module`'s body (or the module the page was opened
    /// at): a location asked for on a page already open.
    pub fn reveal_in(&mut self, module: Option<String>, lines: Lines, cx: &mut Context<Self>) {
        if module.is_some() {
            self.asked = module;
        }
        self.reveal(lines, cx);
    }
    /// The section kept in view while the page settles, if any.
    pub fn pinned(&self) -> Option<&str> {
        self.pinned.as_deref()
    }
    /// The author took the page (a scroll, a press, a key): the section is
    /// no longer held in view.
    pub fn release_pin(&mut self, cx: &mut Context<Self>) {
        if self.pinned.take().is_some() {
            cx.notify();
        }
    }
    /// A wheel over the desk beside the page's column (the author,
    /// 2026-12-05: the whole middle column scrolls the page): the page
    /// scrolls by `dy` as the same wheel over it would (GPUI's sign: back up
    /// when positive; the next layout keeps it within the page, as GPUI's
    /// own wheel does), and the author has taken it.
    pub fn wheel(&mut self, dy: Pixels, cx: &mut Context<Self>) {
        self.release_pin(cx);
        let offset = self.scroll.offset();
        let y = offset.y + dy;
        if y != offset.y {
            self.scroll.set_offset(point(offset.x, y));
            cx.notify();
        }
    }
    /// Brings the page's child `ix` (a section) into view at the next frame,
    /// once the page has been laid out with it: one that fits as little as
    /// needed to show all of it; one taller than the page (a body as tall as
    /// its text) only if its top is not showing, to its top, so the page head
    /// stays above a body that starts on screen. Nothing is asked of GPUI
    /// while the section shows: its request is carried out at the next
    /// prepaint, by the section's size then (a body that loaded in between
    /// would be put at the top).
    fn show_section(&self, ix: usize) {
        let view = self.scroll.bounds();
        let Some(item) = self.scroll.bounds_for_item(ix) else {
            return;
        };
        let offset = self.scroll.offset().y;
        let (top, bottom) = (item.top() + offset, item.bottom() + offset);
        if item.size.height > view.size.height {
            if top < view.top() || top >= view.bottom() {
                self.scroll.scroll_to_top_of_item(ix);
            }
        } else if top < view.top() || bottom > view.bottom() {
            self.scroll.scroll_to_item(ix);
        }
    }
    /// Where the page and each section stand by the last layout (the
    /// outline rail lists the page's modules by it); `None` before the page
    /// has been laid out.
    pub fn outline_geometry(&self) -> Option<PageGeometry> {
        let view = self.scroll.bounds();
        if view.size.height <= px(0.) {
            return None;
        }
        let height = f64::from(f32::from(view.size.height));
        let sections = (0..self.sections.len())
            .map(|i| {
                self.scroll
                    .bounds_for_item(self.first_section + i)
                    .map(|b| f64::from(f32::from(b.top() - view.top())))
            })
            .collect();
        Some(PageGeometry {
            scroll: f64::from(f32::from(-self.scroll.offset().y)).max(0.),
            view: height,
            total: f64::from(f32::from(self.scroll.max_offset().y)) + height,
            sections,
        })
    }
    /// Puts section `ix` (of [`Self::sections`]) at the top of the page:
    /// the outline rail's module rows. The author took the page.
    pub fn scroll_to_section(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.pinned = None;
        self.scroll.scroll_to_top_of_item(self.first_section + ix);
        cx.notify();
    }
    /// How much of its name a module shows, the child `at` of the page: on
    /// the desk it goes under the title row, whose buttons are see-through
    /// (「正文」 read as one more of them), so it fades on its way there.
    fn name_shows(&self, at: usize) -> f32 {
        const FADE: f32 = 12.0;
        self.scroll.bounds_for_item(at).map_or(1.0, |item| {
            let top = f32::from(item.top() + self.scroll.offset().y);
            ((top - crate::workspace::TITLEBAR_HEIGHT) / FADE + 1.0).clamp(0.0, 1.0)
        })
    }
    /// The requested module, otherwise the first prose editor, takes typing
    /// when its tab returns to the front. Placeholders use the page's handle.
    pub fn preferred_focus(&self) -> FocusHandle {
        let selected = self.asked.as_deref().or(match &self.target {
            Target::Entry { module, .. } => module.as_ref().map(|m| m.as_str()),
            _ => None,
        });
        let section = match selected {
            Some(id) => self.sections.iter().find(|s| s.id == id),
            None => self.sections.iter().find(|s| s.kind == "prose"),
        };
        section
            .and_then(|s| self.parts.get(&format!("module:{}", s.id)))
            .and_then(|(_, part)| part.focus.clone())
            .unwrap_or_else(|| self.focus.clone())
    }
    /// Only the module views currently retained by this particular page.
    /// The prose views on this entry page, in section order.
    pub fn prose_views(&self) -> impl Iterator<Item = gpui::AnyView> + '_ {
        self.sections
            .iter()
            .filter(|section| section.kind == "prose")
            .filter_map(|section| {
                self.parts
                    .get(&format!("module:{}", section.id))
                    .map(|(_, part)| part.view.clone())
            })
    }

    pub fn scroll_handle(&self) -> &ScrollHandle {
        &self.scroll
    }

    pub(crate) fn editor_views(&self) -> Vec<(String, EntityId)> {
        self.sections
            .iter()
            .filter_map(|section| {
                let (_, part) = self.parts.get(&format!("module:{}", section.id))?;
                Some((section.id.clone(), part.view.entity_id()))
            })
            .collect()
    }
    pub fn state(&self) -> serde_json::Value {
        serde_json::json!({ "target": self.target.key(), "sections": self.sections, "module": match &self.target { Target::Entry { module, .. } => module.as_ref().map(ToString::to_string), _ => None }, "reveal": self.revealed, "head": self.parts.contains_key("head") })
    }
    fn entry_host(&self, id: &str, cx: &Context<Self>) -> EntryHost {
        EntryHost {
            page: self.host.clone(),
            entry: id.to_owned(),
            entry_page: cx.entity().downgrade(),
        }
    }
    /// What takes the caret when the head hands it to the text: the first
    /// body's, if the entry has one.
    pub fn body_focus(&self) -> Option<FocusHandle> {
        self.sections
            .iter()
            .filter(|s| s.kind == "prose")
            .find_map(|s| self.parts.get(&format!("module:{}", s.id)))
            .and_then(|(_, part)| part.focus.clone())
    }
    fn mount_module(
        &mut self,
        id: &str,
        module: ModuleSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = format!("module:{}", module.id);
        if self
            .parts
            .get(&key)
            .is_some_and(|(kind, _)| kind != &module.kind)
        {
            self.parts.remove(&key);
        }
        if !self.parts.contains_key(&key)
            && let Some(part) = super::module_view(
                ModuleHost {
                    page: self.host.clone(),
                    entry: id.into(),
                    module: module.clone(),
                },
                window,
                cx,
            )
        {
            if let Some(page_scroll) = &part.page_scroll {
                page_scroll(
                    gpui_prose::render::PageScroll {
                        handle: self.scroll.clone(),
                        for_author: self.author_scrolled.clone(),
                    },
                    cx,
                );
            }
            self.parts.insert(key.clone(), (module.kind.clone(), part));
        }
        self.sections.push(Section {
            id: module.id,
            kind: module.kind,
            name: module.name,
            registered: self.parts.contains_key(&key),
            display: None,
        });
    }
    /// Whether a phone's page shows `module` as one line until it is pressed
    /// (the phone prototype's `.fold1`): the fields and values that stand
    /// before the page's text, so that the page opens on the text.
    pub fn folds(&self, module: &Section) -> bool {
        matches!(module.kind.as_str(), "fields" | "kv")
            && self
                .sections
                .iter()
                .skip_while(|s| s.id != module.id)
                .any(|s| s.kind == "prose")
    }

    /// Whether a phone's page leaves out the line over `module`: its only
    /// text's name says nothing the page does not show. The line stays while
    /// it carries a comment on the module, which has nowhere else to be seen.
    pub fn unnamed(&self, module: &Section) -> bool {
        let Target::Entry { id, .. } = &self.target else {
            return false;
        };
        module.kind == "prose"
            && self.sections.iter().filter(|s| s.kind == "prose").count() == 1
            && self
                .host
                .book
                .v3()
                .is_some_and(|b| b.module_header_comments(id.as_str(), &module.id).is_empty())
    }

    /// Opens or folds `module`'s line on a phone's page.
    pub fn toggle_fold(&mut self, module: &str, cx: &mut Context<Self>) {
        if !self.unfolded.remove(module) {
            self.unfolded.insert(module.to_owned());
        }
        cx.notify();
    }

    /// The first words of what a folded module holds: the entry's summary,
    /// on the line of the module it is written in.
    fn fold_words(&self, module: &str) -> Option<SharedString> {
        let Target::Entry { id, .. } = &self.target else {
            return None;
        };
        let v3 = self.host.book.v3()?;
        let entry = v3.entry(id.as_str())?;
        let spec = v3
            .template_of(id.as_str())?
            .modules
            .iter()
            .find(|m| m.id == module)?;
        let field = spec.config.summary_field.as_deref()?;
        let dr_workspace::commands::v3::types::FieldValue::Text(text) =
            entry.fields.get(module)?.get(field)?
        else {
            return None;
        };
        let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
        (!line.is_empty()).then(|| line.into())
    }

    /// `at`: which child of the page it is.
    fn render_module(
        &self,
        module: &Section,
        at: usize,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let key = format!("module:{}", module.id);
        let theme = Theme::of(window, cx);
        let phone = theme.touch();
        let folds = phone && self.folds(module);
        let folded = folds && !self.unfolded.contains(&module.id);
        let selector = format!("v3-section-{}", module.id);
        let entry_id = match &self.target {
            Target::Entry { id, .. } => Some(id.as_str()),
            _ => None,
        };
        let mod_comments = entry_id
            .and_then(|eid| {
                self.host
                    .book
                    .v3()
                    .map(|b| b.module_header_comments(eid, &module.id))
            })
            .unwrap_or_default();
        let mod_ul = crate::comment_underline(
            SharedString::from(format!("v3-mod-ul-{}", module.id)),
            mod_comments,
            self.host.workspace.clone(),
            cx,
        );
        let head_group: SharedString = format!("v3-mod-head-{}", module.id).into();
        let comment_btn = entry_id.map(|eid| {
            let ws = self.host.workspace.clone();
            let eid = eid.to_owned();
            let mid = module.id.clone();
            let label = t(cx, keys::v3_review::WRITE_COMMENT);
            div()
                .id(SharedString::from(format!("v3-mod-comment-{}", module.id)))
                .debug_selector({
                    let id = module.id.clone();
                    move || format!("v3-mod-comment-{id}")
                })
                .size(px(if phone { PHONE_TOOL } else { 22.0 }))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.0))
                .cursor_pointer()
                .role(gpui::Role::Button)
                .aria_label(label.clone())
                .when(!phone, |el| {
                    el.tooltip(dr_ui::components::tooltip::tooltip(label))
                })
                // No pointer rests on a phone's page: always there, faint.
                .map(|el| {
                    if phone {
                        el.mr(px(-11.0))
                    } else {
                        el.invisible()
                            .group_hover(head_group.clone(), |st| st.visible())
                            .hover(|st| st.bg(theme.palette.wash_hover()))
                    }
                })
                .on_click(move |e, window, cx| {
                    cx.stop_propagation();
                    if let Some(ws) = ws.upgrade() {
                        let pos = e.position();
                        let eid = eid.clone();
                        let mid = mid.clone();
                        ws.update(cx, |ws, cx| {
                            ws.open_module_composer(&eid, &mid, Some(pos), None, window, cx);
                        });
                    }
                })
                .child(dr_ui::sand::icon(
                    Icon::CommentPlus,
                    if phone { 18.0 } else { 15.0 },
                    theme.palette.ink(4).solid(),
                ))
        });
        let head_action = self
            .parts
            .get(&key)
            .and_then(|(_, part)| part.head_action.clone())
            .map(|action| action(window, cx));
        let part = self.parts.get(&key).map(|(_, p)| p);
        let view = part.map(|p| p.view.clone());
        // r1204 「纸片一摞」: the prose is written on the one raised sheet;
        // every other module lies on a slip on the desk, unless its look
        // draws its own paper (a custom module's edge, ground or corner).
        let surface = if module.kind == "prose" {
            Surface::Sheet
        } else if part
            .and_then(|p| p.own_surface.as_ref())
            .is_some_and(|own| own(cx))
        {
            Surface::Own
        } else {
            Surface::Slip
        };
        // The module's name on the desk above its paper; its comment and its
        // own action at the right, shown while the pointer is on the module.
        let label = if folds {
            self.fold_line(module, folded, mod_ul, comment_btn, head_action, &theme, cx)
        } else {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .min_h(px(if phone { PHONE_TOOL } else { 22.0 }))
                .when(!phone, |el| {
                    let shows = self.name_shows(at);
                    let id = module.id.clone();
                    el.opacity(shows).when(shows > 0.0, |el| {
                        el.debug_selector(move || format!("v3-mod-name-{id}"))
                    })
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(paper::label(module.name.clone(), &theme))
                        .children(mod_ul),
                )
                .children(comment_btn)
                .children(head_action)
        };
        let paper_id = |what: &str| SharedString::from(format!("v3-{what}-{}", module.id));
        let (what, body): (&str, AnyElement) = match surface {
            Surface::Sheet => {
                // An empty body still gives the sheet some height: a page
                // that is the body alone more of it.
                let alone = self
                    .sections
                    .iter()
                    .filter(|s| Block::of(&s.kind).is_none() && s.kind != "settings")
                    .count()
                    == 1;
                let min = match (phone, alone) {
                    (false, true) => SHEET_MIN_ALONE,
                    (false, false) => SHEET_MIN,
                    (true, true) => PHONE_SHEET_MIN_ALONE,
                    (true, false) => PHONE_SHEET_MIN,
                };
                (
                    "sheet",
                    paper::sheet(
                        paper_id("sheet"),
                        &theme,
                        // The body takes all of it, so the blank under the
                        // text is a place to click.
                        div().min_h(px(min)).flex().flex_col().children(view),
                    )
                    .into_any_element(),
                )
            }
            Surface::Slip => (
                "slip",
                paper::slip(paper_id("slip"), &theme, div().min_w_0().children(view))
                    .into_any_element(),
            ),
            Surface::Own => (
                "own",
                div()
                    .id(paper_id("own"))
                    .w_full()
                    .min_w_0()
                    .children(view)
                    .into_any_element(),
            ),
        };
        let paper_selector = paper_id(what);
        let ground = match surface {
            Surface::Sheet => Some(theme.palette.page),
            Surface::Slip => Some(theme.palette.paper),
            Surface::Own => None,
        };
        div()
            .id(SharedString::from(key.clone()))
            .debug_selector(move || selector.clone())
            .group(head_group)
            .flex()
            .flex_col()
            .gap(px(if phone { 0.0 } else { paper::LABEL_GAP }))
            // The text is as wide as the phone's page and brings its own
            // room at the sides; its name stands over it.
            .when(!(phone && self.unnamed(module)), |el| {
                el.child(if surface == Surface::Sheet {
                    div()
                        .when(phone, |el| el.px(px(paper::PHONE_INSET)))
                        .child(label)
                } else {
                    label
                })
            })
            .when(!folded, |el| {
                el.child(
                    div()
                        .debug_selector(move || paper_selector.to_string())
                        .relative()
                        .w_full()
                        .min_w_0()
                        .children(ground.map(|ground| self.paper_probe(ground)))
                        .child(body),
                )
            })
            .into_any_element()
    }

    /// The sheets and slips of this page as last drawn, each with what it is
    /// drawn on.
    pub(crate) fn papers(&self) -> Papers {
        self.papers.clone()
    }

    /// Notes where the paper it lies in is, of colour `ground`.
    fn paper_probe(&self, ground: Rgb) -> impl IntoElement + use<> {
        let papers = self.papers.clone();
        gpui::canvas(
            move |at, _, _| papers.borrow_mut().push((at, ground)),
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    /// A module's line before the text on a phone's page: its name, what it
    /// says first, and the arrow that opens it.
    #[allow(clippy::too_many_arguments)]
    fn fold_line(
        &self,
        module: &Section,
        folded: bool,
        underline: Option<AnyElement>,
        comment: Option<Stateful<Div>>,
        action: Option<AnyElement>,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> Div {
        let (p, s) = (theme.palette, theme.scale);
        let words = folded.then(|| self.fold_words(&module.id)).flatten();
        let id = module.id.clone();
        let selector = format!("v3-fold-{}", module.id);
        let press = div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .flex_1()
            .min_w_0()
            .min_h(px(FOLD_LINE))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .cursor_pointer()
            .role(gpui::Role::Button)
            .aria_label(module.name.clone())
            .aria_expanded(!folded)
            .font_role(FontRole::Ui)
            .type_px(s.label, s.line_body)
            .text_color(p.ink(3).solid())
            .on_click(cx.listener(move |page, _, _, cx| page.toggle_fold(&id, cx)))
            .child(
                div()
                    .flex_none()
                    .max_w(relative(0.6))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .truncate()
                            .weight(dr_ui::fonts::weight::MEDIUM)
                            .text_color(p.ink(2).solid())
                            .child(module.name.clone()),
                    )
                    .children(underline),
            )
            .child(div().flex_1().min_w_0().truncate().children(words))
            .child(sand::icon(
                if folded {
                    Icon::ChevronDown
                } else {
                    Icon::ChevronUp
                },
                16.0,
                p.ink(3).solid(),
            ));
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .child(press)
            .when(!folded, |el| el.children(comment).children(action))
    }
    /// Mounts `block`'s list while its switch is on, and notes its section
    /// (a block is on the page whether its switch is on or off).
    fn mount_block(
        &mut self,
        id: &str,
        block: Block,
        section_id: String,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let book = self.host.book.clone();
        let key = block.part().to_owned();
        let display = book
            .v3()
            .and_then(|v| v.levels.get(id))
            .map(|l| l.settings.display.clone())
            .filter(|_| block.on(&book, id));
        match display.clone() {
            Some(display) => {
                if self
                    .parts
                    .get(&key)
                    .is_some_and(|(kind, _)| kind != &display)
                {
                    self.parts.remove(&key);
                }
                if !self.parts.contains_key(&key)
                    && let Some(view) = super::level_display(
                        LevelHost {
                            page: self.host.clone(),
                            level: id.to_string(),
                            surface: block.surface(),
                            second: false,
                        },
                        window,
                        cx,
                    )
                {
                    self.parts.insert(key.clone(), (display, view));
                }
            }
            None => {
                self.parts.remove(&key);
            }
        }
        self.sections.push(Section {
            id: section_id,
            kind: block.kind().to_owned(),
            name,
            registered: self.parts.contains_key(&key),
            display,
        });
    }
    pub fn sync_parts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let book = self.host.book.clone();
        self.sections.clear();
        let Some(v3) = book.v3() else {
            self.synced = false;
            return;
        };
        let mut active: Vec<String> = Vec::new();
        if let Target::Entry { id, .. } = self.target.clone()
            && v3.entry(id.as_str()).is_some()
        {
            let id = id.to_string();
            if !self.parts.contains_key("head")
                && let Some(head) = super::entry_head(self.entry_host(&id, cx), window, cx)
            {
                self.parts.insert("head".into(), ("head".into(), head));
            }
            if self.full_editor.is_some() {
                if v3.has_below(&id)
                    && !self.parts.contains_key("settings")
                    && let Some(view) = super::level_settings(
                        LevelHost {
                            page: self.host.clone(),
                            level: id,
                            surface: DisplaySurface::Page,
                            second: false,
                        },
                        window,
                        cx,
                    )
                {
                    self.parts
                        .insert("settings".into(), ("settings".into(), view));
                }
                self.synced = true;
                return;
            }
            active.push("head".into());
            for (place, makers) in [
                ("head-part:", super::entry_head_parts(cx)),
                (FOOT, super::entry_foot_parts(cx)),
            ] {
                for (i, make) in makers.into_iter().enumerate() {
                    let key = format!("{place}{i}");
                    if !self.parts.contains_key(&key)
                        && let Some(part) = make(self.entry_host(&id, cx), window, cx)
                    {
                        self.parts.insert(key.clone(), (place.into(), part));
                    }
                    active.push(key);
                }
            }
            let mut placed = (false, false);
            if let Some(template) = v3.template_of(&id) {
                for spec in &template.modules {
                    match Block::of(&spec.kind) {
                        Some(Block::Below) if !placed.0 => {
                            placed.0 = true;
                            self.mount_block(
                                &id,
                                Block::Below,
                                spec.id.clone(),
                                spec.name.clone(),
                                window,
                                cx,
                            );
                        }
                        Some(Block::Attached) if !placed.1 => {
                            placed.1 = true;
                            self.mount_block(
                                &id,
                                Block::Attached,
                                spec.id.clone(),
                                spec.name.clone(),
                                window,
                                cx,
                            );
                        }
                        Some(_) => {}
                        None => self.mount_module(&id, spec.clone(), window, cx),
                    }
                }
            }
            // A template without the module places the block after the
            // modules, 「挂在这里的条目」 after 「下面的条目」.
            if !placed.0 {
                let name = t(cx, keys::v3_shell::CHILDREN_ENTRIES).to_string();
                self.mount_block(&id, Block::Below, "display".into(), name, window, cx);
            }
            if !placed.1 {
                let name = t(cx, keys::v3_shell::ATTACHED_ENTRIES).to_string();
                self.mount_block(&id, Block::Attached, "members".into(), name, window, cx);
            }
            if v3.has_below(&id) {
                let key = "settings".to_owned();
                if !self.parts.contains_key(&key)
                    && let Some(view) = super::level_settings(
                        LevelHost {
                            page: self.host.clone(),
                            level: id.clone(),
                            surface: DisplaySurface::Page,
                            second: false,
                        },
                        window,
                        cx,
                    )
                {
                    self.parts.insert(key.clone(), ("settings".into(), view));
                }
                self.sections.push(Section {
                    id: key.clone(),
                    kind: "settings".into(),
                    name: t(cx, keys::v3_shell::SETTINGS).to_string(),
                    registered: self.parts.contains_key(&key),
                    display: None,
                });
            }
            for section in &self.sections {
                active.push(match Block::of(&section.kind) {
                    Some(block) => block.part().to_owned(),
                    None if section.kind == "settings" => "settings".into(),
                    None => format!("module:{}", section.id),
                });
            }
        }
        self.parts.retain(|k, _| active.contains(k));
        self.synced = true;
    }

    /// The head drawn until a renderer registers one: the mark and the
    /// title, read-only, and the template's name.
    fn plain_head(&self, id: &str, window: &Window, cx: &App) -> AnyElement {
        let theme = Theme::of(window, cx);
        let book = &self.host.book;
        let Some(v3) = book.v3() else {
            return div().into_any_element();
        };
        let Some(entry) = v3.entry(id) else {
            return div().into_any_element();
        };
        let (mark, color) = book.mark(&self.target);
        let kind_mark = KindMark::new(SharedString::from(format!("v3-entry-mark-{id}")), mark);
        let kind_mark = match color {
            Some(c) => kind_mark.color(c),
            None => kind_mark,
        };
        // Comments on the title (T6): a sand underline, and where the title
        // is, for the composer opened from a menu.
        let title_ul = crate::comment_underline(
            SharedString::from(format!("v3-entry-title-ul-{id}")),
            v3.entry_title_comments(id),
            self.host.workspace.clone(),
            cx,
        );
        let probe_entry_id = id.to_owned();
        let title_probe = canvas(
            move |bounds, _, cx| {
                crate::record_entry_title_bounds(probe_entry_id.clone(), bounds, cx);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(kind_mark)
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_col()
                            .child(title_probe)
                            .child(
                                div()
                                    .font_role(FontRole::Structure)
                                    .type_px(theme.scale.heading, theme.scale.heading + 12.0)
                                    .child(entry.title.clone()),
                            )
                            .children(title_ul),
                    ),
            )
            .children(v3.template_of(id).map(|t| {
                div()
                    .font_role(FontRole::Ui)
                    .type_px(theme.scale.caption, theme.scale.line_caption)
                    .text_color(theme.palette.muted().solid())
                    .child(t.name.clone())
            }))
            .into_any_element()
    }

    fn block_switch(&self, id: &str, block: Block, cx: &App) -> (AnyElement, SharedString) {
        let on = block.on(&self.host.book, id);
        let (switch_id, switch_label) = match block {
            Block::Below => ("v3-entry-level-toggle", keys::v3_shell::LEVEL_SWITCH),
            Block::Attached => ("v3-entry-accept-toggle", keys::v3_levels::ACCEPT),
        };
        let label = t(cx, switch_label);
        let host = self.host.clone();
        let entry = id.to_owned();
        let switch = div()
            .id(switch_id)
            .role(gpui::Role::CheckBox)
            .aria_label(label.clone())
            .aria_toggled(if on {
                gpui::Toggled::True
            } else {
                gpui::Toggled::False
            })
            .flex_none()
            .cursor_pointer()
            .on_click(move |_, window, cx| match block {
                Block::Below => toggle_level(host.clone(), entry.clone(), window, cx),
                Block::Attached => {
                    set_override(&host, &entry, "accept", Some(json!(!on)), cx);
                }
            })
            .child(Switch::new(
                SharedString::from(format!("{switch_id}-switch-{id}")),
                on,
            ));
        (switch.into_any_element(), label)
    }

    /// A block's head: its switch, its name, the switch's name in small
    /// grey, the view that orders it, and 「新建」 while it is on.
    fn block_head(
        &self,
        id: &str,
        block: Block,
        name: &str,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let book = &self.host.book;
        let on = block.on(book, id);
        let (switch, label) = self.block_switch(id, block, cx);
        let view_tag = (block == Block::Attached && on)
            .then(|| book.v3().and_then(|v| v.ordering_view(id)))
            .flatten()
            .map(|view| view_tag(view.name.clone(), window, cx));
        let create = on
            .then(|| {
                let target = super::entry_target(id)?;
                let menu_host = PageMenuHost {
                    workspace: self.host.workspace.clone(),
                    library: Some(self.host.library.clone()),
                    book_id: self.host.book_id.clone(),
                    book: book.clone(),
                };
                let action = match block {
                    Block::Below => EntryAction::New,
                    Block::Attached => EntryAction::NewAttached,
                };
                super::entry_action(action, &target, &menu_host, cx)
            })
            .flatten()
            .map(|run| {
                Button::new(
                    SharedString::from(format!("v3-block-new-{}", block.kind())),
                    t(cx, keys::v3_shell::NEW_ENTRY),
                )
                .small()
                .text()
                .icon(Icon::Plus)
                .on_click(move |_, window, cx| run(window, cx))
            });
        div()
            .id(SharedString::from(format!(
                "v3-block-head-{}",
                block.kind()
            )))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .py(px(9.0))
            .border_b(px(dr_ui::tokens::surface::HAIRLINE))
            .border_color(p.hairline())
            .child(switch)
            .child(
                div()
                    .font_role(FontRole::Structure)
                    .text_color(if on { p.ink(2) } else { p.ink(4) }.solid())
                    .child(name.to_owned()),
            )
            .child(
                div()
                    .font_role(FontRole::Ui)
                    .type_px(theme.scale.caption, theme.scale.line_caption)
                    .text_color(p.muted().solid())
                    .child(label),
            )
            .children(view_tag)
            .map(|head| {
                if theme.touch() {
                    // Too much for one row on a phone.
                    head.flex_wrap()
                        .children(create.map(|create| div().ml_auto().child(create)))
                } else {
                    head.child(div().flex_1()).children(create)
                }
            })
            .into_any_element()
    }

    /// The setting under a block's head: 「自动链接」 for what lives under
    /// it, 「新条目住在」 for what is attached to it.
    fn block_setting(&self, id: &str, block: Block, window: &Window, cx: &App) -> AnyElement {
        let theme = Theme::of(window, cx);
        let book = &self.host.book;
        let Some(v3) = book.v3() else {
            return div().into_any_element();
        };
        let Some(level) = v3.levels.get(id) else {
            return div().into_any_element();
        };
        let row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .font_role(FontRole::Ui)
            .type_px(theme.scale.body, theme.scale.line_body)
            .text_color(theme.palette.ink(2).solid());
        match block {
            Block::Below => {
                let on = level.settings.auto_link;
                let label = t(cx, keys::v3_levels::AUTO_LINK);
                let host = self.host.clone();
                let entry = id.to_owned();
                row.child(
                    div()
                        .id("v3-entry-autolink-toggle")
                        .role(gpui::Role::CheckBox)
                        .aria_label(label.clone())
                        .aria_toggled(if on {
                            gpui::Toggled::True
                        } else {
                            gpui::Toggled::False
                        })
                        .cursor_pointer()
                        .on_click(move |_, _, cx| {
                            // The level's switch: what lives below is set
                            // the same, new entries start that way
                            // (`kernel-v5.md` §16).
                            set_auto_link(&host, &entry, !on, true, cx);
                        })
                        .child(Switch::new(
                            SharedString::from(format!("v3-entry-autolink-switch-{id}")),
                            on,
                        )),
                )
                .child(label)
                .into_any_element()
            }
            Block::Attached => {
                let entry = v3.entry(id);
                let unset = match entry {
                    Some(e) if e.level => e.title.clone().into(),
                    _ => t(cx, keys::v3_shell::OUTERMOST),
                };
                let mut homes: Vec<(Option<String>, Choice)> =
                    vec![(None, Choice::new(Icon::Layers, unset))];
                homes.extend(v3.entries.iter().filter(|e| e.level).map(|e| {
                    let (mark, color) = super::entry_target(&e.id)
                        .map(|t| book.mark(&t))
                        .unwrap_or((sand::Kind::Element, None));
                    (
                        Some(e.id.clone()),
                        Choice::new(RowIcon::Mark(mark, color), e.title.clone()),
                    )
                }));
                let selected = level
                    .settings
                    .home
                    .as_ref()
                    .and_then(|home| homes.iter().position(|(id, _)| id.as_ref() == Some(home)))
                    .unwrap_or(0);
                let ids: Vec<Option<String>> = homes.iter().map(|(id, _)| id.clone()).collect();
                let host = self.host.clone();
                let entry = id.to_owned();
                row.child(t(cx, keys::v3_levels::HOME))
                    .child(
                        div().id("v3-entry-home").child(
                            Select::new(
                                SharedString::from(format!("v3-entry-home-{id}")),
                                homes.into_iter().map(|(_, c)| c).collect(),
                                selected,
                            )
                            .on_change(move |ix, _, cx| {
                                let value = ids.get(ix).cloned().flatten();
                                set_override(&host, &entry, "home", Some(json!(value)), cx);
                            }),
                        ),
                    )
                    .into_any_element()
            }
        }
    }

    fn render_block(
        &self,
        id: &str,
        block: Block,
        section: &Section,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let on = block.on(&self.host.book, id);
        let list = on.then(|| match self.parts.get(block.part()) {
            Some((_, p)) => p.view.clone().into_any_element(),
            None if block == Block::Below => placeholder_display(&self.host, id, cx),
            None => div().into_any_element(),
        });
        // 「自动链接」 only manages what lives under the entry.
        let setting = on.then(|| self.block_setting(id, block, window, cx));
        div()
            .id(SharedString::from(format!("section:{}", section.id)))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(self.block_head(id, block, &section.name, window, cx))
            .children(setting)
            .children(list)
            .into_any_element()
    }
}

/// A small tag naming the view whose scale orders a list.
pub fn view_tag(name: impl Into<SharedString>, window: &Window, cx: &App) -> AnyElement {
    let theme = Theme::of(window, cx);
    let ink = theme.palette.muted().solid();
    let name = name.into();
    div()
        .id(SharedString::from(format!("v3-view-tag-{name}")))
        .role(gpui::Role::Label)
        .aria_label(name.clone())
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .font_role(FontRole::Ui)
        .type_px(theme.scale.caption, theme.scale.line_caption)
        .text_color(ink)
        .child(sand::icon(Icon::LanesStagger, 11.0, ink))
        .child(name)
        .into_any_element()
}

/// Writes `key` of `id`'s own level settings (`entry.update`'s
/// `overrides`; `None` defers to the template again), held to what the
/// page showed. A refused write says so in a notice.
pub fn set_override(
    host: &PageViewHost,
    id: &str,
    key: &'static str,
    value: Option<Value>,
    cx: &mut App,
) {
    if !host_still_valid(host, cx) {
        return;
    }
    let Some(v) = host.book.v3() else {
        return;
    };
    let Some(entry) = v.entry(id) else {
        return;
    };
    let mut overrides = entry
        .overrides
        .as_ref()
        .and_then(|o| serde_json::to_value(o).ok())
        .unwrap_or_else(|| json!({}));
    let Some(map) = overrides.as_object_mut() else {
        return;
    };
    match value {
        Some(value) => {
            map.insert(key.into(), value);
        }
        None => {
            map.remove(key);
        }
    }
    let input = json!({ "book": host.book_id, "id": id, "overrides": overrides });
    let guard = WritePreconditions {
        require_all: false,
        ..v.guard_for(&input)
    };
    let lib = host.library.clone();
    let job = cx
        .background_executor()
        .spawn(async move { lib.call_guarded(&Actor::User, "entry.update", input, guard) });
    let host = host.clone();
    cx.spawn(async move |cx| {
        if let Err(error) = job.await {
            log::warn!("entry setting write failed: {error}");
            cx.update(|cx| toast_save_failed(&host, cx));
        }
    })
    .detach();
}

/// Turns 「自动链接」 of `id` on or off (`kernel-v5.md` §16): the entry's own
/// (`entry.set_auto_link`), or with `below` the level's, which sets what
/// lives below the same (`entry.set_below_auto_link`). Held to what the page
/// showed. Refused because a name would then be two linked entries', it
/// says which name and whose ([`auto_link_refusal`]); any other refusal
/// says 「未能保存」.
pub fn set_auto_link(host: &PageViewHost, id: &str, on: bool, below: bool, cx: &mut App) {
    if !host_still_valid(host, cx) {
        return;
    }
    let Some(v) = host.book.v3() else {
        return;
    };
    if v.entry(id).is_none() {
        return;
    }
    let command = if below {
        "entry.set_below_auto_link"
    } else {
        "entry.set_auto_link"
    };
    let input = json!({ "book": host.book_id, "id": id, "auto_link": on });
    let guard = WritePreconditions {
        require_all: false,
        ..v.guard_for(&input)
    };
    let lib = host.library.clone();
    let job = cx
        .background_executor()
        .spawn(async move { lib.call_guarded(&Actor::User, command, input, guard) });
    let host = host.clone();
    cx.spawn(async move |cx| {
        if let Err(error) = job.await {
            log::warn!("automatic linking write failed: {error}");
            cx.update(|cx| match auto_link_refusal(&error, cx) {
                Some(text) => toast_failed(&host, text, cx),
                None => toast_save_failed(&host, cx),
            });
        }
    })
    .detach();
}

/// What a refused 「自动链接」 says when the switch would give a name to two
/// linked entries (`V3-AUTOLINK-NAME-UNIQUE`; a level's switch says the
/// first such name): 「没有打开：「{名字}」已经是「{另一个条目}」的名字或别名。」.
/// `None` for any other refusal.
pub fn auto_link_refusal(error: &dr_workspace::WsError, cx: &App) -> Option<SharedString> {
    let dr_workspace::WsError::Violation(v) = error else {
        return None;
    };
    let clash = v.clash.as_ref()?;
    Some(tf(
        cx,
        keys::v3_levels::AUTO_LINK_NAME_TAKEN,
        &[("name", &clash.name), ("other", &clash.other_title)],
    ))
}

impl EntryPage {
    /// The entry's own 「自动链接」, the last row of the switches at the
    /// bottom of the page (under 「挂在这里的条目」, `kernel-v5.md` §16): its
    /// switch and its name, grey while it is off, as the blocks' heads.
    fn own_auto_link_row(&self, id: &str, window: &Window, cx: &App) -> AnyElement {
        let theme = Theme::of(window, cx);
        let p = &theme.palette;
        let on = self
            .host
            .book
            .v3()
            .and_then(|v| v.entry(id))
            .is_some_and(|e| e.auto_link);
        let label = t(cx, keys::v3_levels::AUTO_LINK);
        let host = self.host.clone();
        let entry = id.to_owned();
        let switch = div()
            .id("v3-entry-own-autolink-toggle")
            .role(gpui::Role::CheckBox)
            .aria_label(label.clone())
            .aria_toggled(if on {
                gpui::Toggled::True
            } else {
                gpui::Toggled::False
            })
            .flex_none()
            .cursor_pointer()
            .on_click(move |_, _, cx| set_auto_link(&host, &entry, !on, false, cx))
            .child(Switch::new(
                SharedString::from(format!("v3-entry-own-autolink-switch-{id}")),
                on,
            ));
        div()
            .id("v3-entry-own-autolink")
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .py(px(9.0))
            .border_b(px(dr_ui::tokens::surface::HAIRLINE))
            .border_color(p.hairline())
            .child(switch)
            .child(
                div()
                    .font_role(FontRole::Structure)
                    .text_color(if on { p.ink(2) } else { p.ink(4) }.solid())
                    .child(label),
            )
            .into_any_element()
    }

    fn render_settings(&self, full: crate::pages::RunRow, window: &Window, cx: &App) -> AnyElement {
        let Target::Entry { id, .. } = &self.target else {
            return div().into_any_element();
        };
        let id = id.as_str();
        let head = self
            .parts
            .get("head")
            .map(|(_, part)| part.view.clone().into_any_element())
            .unwrap_or_else(|| self.plain_head(id, window, cx));
        let mut body = div().flex().flex_col().gap(px(12.0)).child(head);
        for block in [Block::Below, Block::Attached] {
            let (switch, label) = self.block_switch(id, block, cx);
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(switch)
                    .child(label),
            );
            if block.on(&self.host.book, id) {
                body = body.child(self.block_setting(id, block, window, cx));
            }
        }
        body = body.child(self.own_auto_link_row(id, window, cx));
        if let Some((_, settings)) = self.parts.get("settings") {
            body = body
                .child(t(cx, keys::template_editor::CHILDREN))
                .child(settings.view.clone());
        }
        if let Some(template) = self.host.book.v3().and_then(|v| v.template_of(id)) {
            body = body.child(t(cx, keys::template_editor::MODULES)).children(
                template
                    .modules
                    .iter()
                    .map(|module| div().child(module.name.clone())),
            );
        }
        div()
            .id("v5-entry-quick-settings")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .child(
                scroll_y("v5-entry-quick-scroll")
                    .flex_1()
                    .min_h_0()
                    .child(body),
            )
            .child(
                Button::new("v5-structure-full-entry", t(cx, keys::v5_fill::FULL_EDITOR))
                    .small()
                    .on_click(move |_, window, cx| full(window, cx)),
            )
            .into_any_element()
    }
}

impl Render for EntryPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        self.papers.borrow_mut().clear();
        self.sync_parts(window, cx);
        if let Some(full) = &self.full_editor {
            return self.render_settings(full.clone(), window, cx);
        }
        let book = self.host.book.clone();
        let on_desk = matches!(self.target, Target::Entry { .. });
        let mut content = div().flex().flex_col().map(|el| {
            if theme.touch() {
                el.gap(px(PHONE_STACK))
            } else if on_desk {
                el.gap(px(paper::STACK_GAP))
            } else {
                el.gap(px(16.0))
            }
        });
        let Some(v3) = book.v3() else {
            return content.into_any_element();
        };
        match self.target.clone() {
            Target::Entry { id, module } => {
                if let Some(entry) = v3.entry(id.as_str()) {
                    if self.overlay.is_none() {
                        self.overlay = super::entry_overlay(self.entry_host(id.as_str(), cx), cx);
                    }
                    let open_book = entry.level.then(|| {
                        let weak = self.host.workspace.clone();
                        let expected_book = self.host.book_id.clone();
                        let book_target = Target::Book(id.clone());
                        div().debug_selector(|| "v3-entry-open-book".into()).child(
                            Button::new("v3-entry-open-book", t(cx, keys::v3_shell::BOOK_VIEW))
                                .small()
                                .icon(Icon::OpenBook)
                                .on_click(move |_, _, cx| {
                                    if let Some(ws) = weak.upgrade() {
                                        ws.update(cx, |ws, cx| {
                                            if ws.book_id == expected_book
                                                && ws.book.exists(&book_target)
                                            {
                                                ws.open(book_target.clone(), Open::KEEP, cx);
                                            }
                                        });
                                    }
                                }),
                        )
                    });
                    let head = match self.parts.get("head") {
                        Some((_, p)) => p.view.clone().into_any_element(),
                        None => self.plain_head(id.as_str(), window, cx),
                    };
                    // r1204 「纸片一摞」: the head, the slips and the
                    // switches under them take the slip's share of the
                    // column, centred; the prose sheet takes all of it.
                    let mut children: Vec<AnyElement> = vec![
                        paper::aside(
                            div()
                                .debug_selector(|| "v3-entry-head".into())
                                .child(dr_ui::touch::settles("v3-entry-page"))
                                .flex()
                                .flex_row()
                                .items_start()
                                .justify_between()
                                .gap(px(16.0))
                                .mb(px(6.0))
                                .child(div().flex_1().min_w_0().child(head))
                                .child(div().flex_none().children(open_book)),
                            &theme,
                        )
                        .into_any_element(),
                    ];
                    for (key, (_, part)) in &self.parts {
                        if key.starts_with("head-part:") {
                            children.push(
                                paper::aside(div().child(part.view.clone()), &theme)
                                    .into_any_element(),
                            );
                        }
                    }
                    let first_section = children.len();
                    self.first_section = first_section;
                    // A module filling the middle column (CM2): the page is
                    // its head and that module alone.
                    let filled = crate::workspace::FilledModule::of(cx)
                        .filter(|f| f.entry == id.as_str())
                        .map(|f| f.module);
                    for section in self.sections.clone() {
                        if filled.as_ref().is_some_and(|m| *m != section.id) {
                            continue;
                        }
                        let element = match Block::of(&section.kind) {
                            Some(Block::Attached) => {
                                // 「挂在这里的条目」, then the entry's own
                                // 「自动链接」 (`kernel-v5.md` §16), one item
                                // of the page's list.
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(16.0))
                                    .child(self.render_block(
                                        id.as_str(),
                                        Block::Attached,
                                        &section,
                                        window,
                                        cx,
                                    ))
                                    .child(self.own_auto_link_row(id.as_str(), window, cx))
                                    .into_any_element()
                            }
                            Some(block) => {
                                self.render_block(id.as_str(), block, &section, window, cx)
                            }
                            None if section.kind == "settings" => {
                                let settings = match self.parts.get("settings") {
                                    Some((_, p)) => p.view.clone().into_any_element(),
                                    None => v3
                                        .levels
                                        .get(id.as_str())
                                        .map(|l| display_name(&l.settings.display, cx))
                                        .map(|n| div().child(n).into_any_element())
                                        .unwrap_or_else(|| div().into_any_element()),
                                };
                                div()
                                    .id("section:settings")
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.0))
                                    .child(t(cx, keys::v3_shell::SETTINGS))
                                    .child(settings)
                                    .into_any_element()
                            }
                            None => self.render_module(&section, children.len(), window, cx),
                        };
                        // The sheet, and a module filling the column, are
                        // the column's width; the rest the slip's share. A
                        // phone's column is the screen: only the sheet,
                        // which brings its own room, goes to its edges.
                        let whole = section.kind == "prose"
                            || filled.is_some() && !dr_ui::touch::is_phone(cx);
                        children.push(if whole {
                            element
                        } else {
                            paper::aside(div().child(element), &theme).into_any_element()
                        });
                    }
                    let feet = || self.parts.iter().filter(|(key, _)| key.starts_with(FOOT));
                    if filled.is_none() {
                        for (_, (_, part)) in feet() {
                            let foot = div().child(part.view.clone());
                            children.push(paper::aside(foot, &theme).into_any_element());
                        }
                    }
                    content = content.children(children);
                    if self.pending_reveal {
                        let asked = self.asked.clone();
                        let wanted = asked
                            .as_deref()
                            .or(module.as_ref().map(|m| m.as_str()))
                            .or_else(|| {
                                self.revealed.and_then(|_| {
                                    self.sections
                                        .iter()
                                        .find(|s| s.kind == "prose")
                                        .map(|s| s.id.as_str())
                                })
                            });
                        if let Some(wanted) = wanted {
                            let reveal = self
                                .parts
                                .get(&format!("module:{wanted}"))
                                .and_then(|(_, part)| part.reveal.clone());
                            // Lines to reveal are the body's own to scroll
                            // to. Otherwise the section stays in view while
                            // the page settles (a body above it grows to its
                            // text's height once it loads), until the author
                            // takes the page.
                            self.pinned = (self.revealed.is_none() || reveal.is_none())
                                .then(|| wanted.to_owned());
                            if let Some(reveal) = reveal {
                                reveal(self.revealed, window, cx);
                            } else if !self.sections.iter().any(|s| s.id == wanted) {
                                for (_, (_, part)) in feet() {
                                    if let Some(reveal) = &part.reveal {
                                        reveal(None, window, cx);
                                    }
                                }
                            }
                        }
                        self.pending_reveal = false;
                    }
                    if self.author_scrolled.replace(false) {
                        self.pinned = None;
                    }
                    if let Some(pinned) = &self.pinned {
                        match self.sections.iter().position(|s| &s.id == pinned) {
                            Some(i) => self.show_section(first_section + i),
                            // Not one of the page's: what it says is at the
                            // foot.
                            None if self.parts.keys().any(|key| key.starts_with(FOOT)) => {
                                self.show_section(first_section + self.sections.len());
                            }
                            None => self.pinned = None,
                        }
                    }
                }
            }
            Target::Template(id) => {
                if let Some(template) = v3.template(id.as_str()) {
                    content = content.child(template.name.clone());
                }
            }
            _ => {}
        }
        if on_desk && !theme.touch() {
            // Put elsewhere while it was laid out (a module brought up): the
            // names are drawn as they stand there (`name_shows`).
            let (scroll, at) = (self.scroll.clone(), self.scroll.offset());
            let this = cx.weak_entity();
            window.on_next_frame(move |_, cx| {
                if scroll.offset() != at {
                    this.update(cx, |_, cx| cx.notify()).ok();
                }
            });
        }
        let page = content
            .id("v3-entry-page")
            .debug_selector(|| "v3-entry-page".into())
            .track_focus(&self.focus)
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .on_scroll(cx.listener(|this, e, _, cx| {
                dr_ui::wheel::around(e, cx);
                cx.stop_propagation();
                if this.pinned.is_some() {
                    this.release_pin(cx);
                }
            }))
            .when(self.pinned.is_some(), |page| {
                // The author takes the page: the named section is no longer
                // held in view. GPUI hands a key to these listeners only when
                // no action took it; the workspace lets go for ⌘Z / ⇧⌘Z it
                // takes for the book (`workspace/undo.rs`).
                page.capture_any_mouse_down(cx.listener(|this, _, _, cx| this.release_pin(cx)))
                    .capture_key_down(cx.listener(|this, _, _, cx| this.release_pin(cx)))
            })
            .map(|page| {
                if theme.touch() {
                    page.pt(px(dr_ui::touch::head(cx) + PHONE_TOP))
                        .pb(px(dr_ui::touch::foot(cx) + PHONE_BOTTOM))
                        .bg(theme.palette.page.solid())
                } else {
                    page.pt(px(DESK_TOP))
                        .pb(px(if on_desk { DESK_BOTTOM } else { 96.0 }))
                }
            })
            // An entry's page lies on the desk (the stage draws no sheet
            // under it), with room at the sides for its sheet's shadow,
            // which the scrolling page would otherwise cut off; anything
            // else is written on the stage's sheet.
            .map(|page| {
                if on_desk {
                    page.px(px(paper::SHEET_REACH))
                } else {
                    page.px(px(32.0))
                }
            })
            .font_role(FontRole::Structure)
            .text_color(theme.palette.ink(1).solid())
            .into_any_element();
        let ticks: Vec<AnyElement> = self
            .sections
            .iter()
            .filter_map(|s| self.parts.get(&format!("module:{}", s.id)))
            .filter_map(|(_, part)| part.tick_strip.clone())
            .filter_map(|make| make(window, cx))
            .collect();
        if self.overlay.is_some() || !ticks.is_empty() {
            div()
                .relative()
                .size_full()
                .child(page)
                .children(self.overlay.clone())
                .when(!ticks.is_empty(), |el| {
                    el.child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .right_0()
                            .w(px(14.0))
                            .children(ticks),
                    )
                })
                .into_any_element()
        } else {
            page
        }
    }
}

pub fn display_name(display: &str, cx: &App) -> SharedString {
    let key = match display {
        "list" => keys::v3_shell::LIST,
        "grid" => keys::v3_shell::GRID,
        "board" => keys::v3_shell::BOARD,
        "island" => keys::v3_shell::ISLANDS,
        _ => return display.to_owned().into(),
    };
    t(cx, key)
}

/// Where an attached entry lives, as the 「挂在这里的条目」 rows say it
/// (「住在「构想」」, or the outermost entries).
pub fn lives_in(book: &Book, id: &str, cx: &App) -> SharedString {
    let parent = book
        .v3()
        .and_then(|v| v.entry(id))
        .and_then(|e| e.parent.as_deref())
        .and_then(|p| book.v3().and_then(|v| v.entry(p)));
    match parent {
        Some(p) => tf(cx, keys::v3_shell::LIVES_IN, &[("name", &p.title)]),
        None => t(cx, keys::v3_shell::LIVES_OUTERMOST),
    }
}

/// Minimal navigable fallback, also used by the sidebar until G2 registers its
/// displays. Resident and accepted entries share the same target and appearance.
pub fn placeholder_display(host: &PageViewHost, level: &str, cx: &App) -> AnyElement {
    let Some(book) = host.book.v3() else {
        return div().into_any_element();
    };
    let Some(level) = book.levels.get(level) else {
        return div().into_any_element();
    };
    let mut seen = std::collections::BTreeSet::new();
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .children(
            level
                .children
                .iter()
                .chain(&level.members)
                .filter(|id| seen.insert(*id))
                .filter_map(|id| {
                    let entry = book.entry(id)?;
                    let target = super::entry_target(id)?;
                    let weak = host.workspace.clone();
                    let (mark, color) = host.book.mark(&target);
                    let selected = weak
                        .upgrade()
                        .is_some_and(|ws| ws.read(cx).nav.is_selected(&target));
                    let card_target = target.clone();
                    let card_ws = weak.upgrade();
                    let cell = dr_ui::components::SandCell::new(
                        SharedString::from(format!("v3-row-{id}")),
                        entry.title.clone(),
                    )
                    .mark(mark)
                    .color_opt(color)
                    .selected(selected)
                    .on_click(move |event, _, cx| {
                        if let Some(ws) = weak.upgrade() {
                            ws.update(cx, |ws, cx| {
                                ws.open(
                                    target.clone(),
                                    if event.click_count() > 1 {
                                        Open::KEEP
                                    } else {
                                        Open::PREVIEW
                                    },
                                    cx,
                                )
                            });
                        }
                    });
                    Some(match card_ws {
                        Some(ws) => crate::workspace::page_hover_card(
                            format!("v3-entry-{id}"),
                            cell,
                            &card_target,
                            &ws,
                            Default::default(),
                            cx,
                        ),
                        None => cell.into_any_element(),
                    })
                }),
        )
        .into_any_element()
}
