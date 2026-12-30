//! The left column (`kernel-v5.md` §5, the second Tab prototype of
//! 2026-11-15): the project's Tabs and what the selected one shows, then the
//! template collection.
//!
//! A Tab is mounted on the root (「全部」, always there), an entry that holds
//! entries (living under it or attached to it), or the book, and is called by
//! what it is mounted on. It cannot mount a view (DV, 2026-11-16); one a book
//! stored from before reads as gone. The row scrolls sideways; the manage
//! button (筝柱) at its end turns managing on: the Tabs jiggle, each but
//! 「全部」 with a remove badge that stays still, they drag along the row to
//! reorder, the row wraps to show them all, and the column below shows the
//! project's structure (`manage.rs`), whose lit rows drag into the row to
//! add a Tab. The button again, Esc or a click outside the column ends it.
//! A Tab whose mount is gone stays, faded; it says so and offers to remove
//! it. Which Tab is selected goes with the project (`tab.select`).
//!
//! The keyboard (KB, `kernel-v5.md` §15 item 48): ⌘⇧L gives the selected
//! Tab's tree the keyboard ([`Sidebar::take_keyboard`]; the tree lands on the
//! row of the page in front), or the Tab row when the Tab shows no tree the
//! keyboard walks (the book, a gone mount, a filled column). On the
//! Tab row the selected Tab has the still ring; ← → choose the Tab before or after
//! (written with `tab.select`, like a click), stopping at the ends, the
//! manage button not on the way; ↓ goes back into the tree; Esc back to the
//! page. A click on a Tab leaves the keyboard where it was, a tree's going
//! into the new Tab's tree. Managing takes no keys; when it ends the
//! keyboard goes back to where it was when it began.
use super::{
    DisplaySurface, LevelHost, ROOT_LEVEL, Rendered,
    manage::{MountDrag, Structure},
    tab_fill::{FillLayout, TabCanvasHost, UnfilledLayout},
    tabs,
};
use crate::{
    actions::left,
    pages::PageViewHost,
    strings::{t, tf},
};
use dr_i18n::keys;
use dr_ui::{
    Theme, anim,
    components::{
        Button, DraggedPill, IconButton, PanelIconButton, Pill, SandCell, Segmented, Sliding,
        overlay, reorder, scroll_x, scroll_y,
    },
    fonts::Role,
    sand::{self, Icon},
    style::DrStyled,
    tokens::{radius, surface},
};
use dr_workspace::commands::v3::types::{ProjectTab, TabMount};
use gpui::{prelude::*, *};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    f32::consts::TAU,
    rc::Rc,
    time::Duration,
    time::Instant,
};

/// A slot's width in the row while something is dragged to that place.
const SLOT_WIDTH: f32 = 40.0;
/// How often the jiggling Tabs are redrawn.
const JIGGLE_FRAME: Duration = Duration::from_millis(33);

/// A Tab dragged along the row while managing.
#[derive(Clone)]
struct TabDrag {
    owner: EntityId,
    tab: String,
    name: SharedString,
}

/// A Tab, or a row of the structure, dragged over the Tab row while
/// managing.
struct RowDrag {
    /// The Tab in the hand; `None` for a row of the structure (a Tab to add).
    tab: Option<String>,
    /// The Tabs as they were drawn when the drag began, and where. Where the
    /// hand would land is read against these, which never move while the
    /// drag lasts (the others making way would move them under the hand).
    ids: Vec<String>,
    rects: Vec<Option<Bounds<Pixels>>>,
    /// Where the hand took the Tab, from its top-left corner.
    grab: Point<Pixels>,
    /// How wide the gap it opens is: the Tab's own width (a slot's for a row
    /// of the structure).
    width: f32,
    /// Where it would land: before the Tab at this index of `ids`
    /// (`ids.len()`: the end). The Tab's own place is a landing like any
    /// other: dropped there nothing moves. `None`: nowhere (a row of the
    /// structure away from the row).
    slot: Option<usize>,
}

impl RowDrag {
    /// Where the Tab in the hand was in the row.
    fn from(&self) -> Option<usize> {
        let tab = self.tab.as_ref()?;
        self.ids.iter().position(|id| id == tab)
    }
    /// Whether it would land where it was.
    fn at_home(&self) -> bool {
        self.from().is_some_and(|from| self.slot == Some(from))
    }
    /// The Tab the gap opens before (`None`: the row's end).
    fn before(&self) -> Option<String> {
        let slot = self.slot?;
        self.ids
            .iter()
            .skip(slot)
            .find(|id| Some(*id) != self.tab.as_ref())
            .cloned()
    }
}

/// A Tab write on its way: what the row shows until the book has it.
struct Pending {
    /// The Tabs as the book had them when it went out: once the book's
    /// differ, it has caught up (or someone else wrote first).
    was: Vec<String>,
    /// The order to show meanwhile (a Tab moved).
    order: Vec<String>,
    /// The gap kept open meanwhile, before which Tab and how wide (a Tab
    /// added: it will stand there).
    gap: Option<(Option<String>, f32)>,
}

/// `ids` with `tab` taken out and put back before `before` (at the end for
/// `None`).
fn reordered(ids: &[String], tab: &str, before: Option<&str>) -> Vec<String> {
    let mut out: Vec<String> = ids.iter().filter(|id| *id != tab).cloned().collect();
    let at = before
        .and_then(|b| out.iter().position(|id| id == b))
        .unwrap_or(out.len());
    out.insert(at, tab.to_owned());
    out
}

/// One thing in the managed row: a Tab, or the gap where the hand would
/// land.
#[derive(Clone, PartialEq)]
enum RowItem {
    Tab(String),
    Gap(f32),
}

pub struct Sidebar {
    host: PageViewHost,
    /// Second pane in a dual-pane left sidebar: independent tab selection and
    /// distinct element-ID prefix so GPUI never sees colliding IDs.
    secondary: bool,
    selected: Option<String>,
    /// The selection the project remembers has been taken (once a book is
    /// open).
    restored: bool,
    /// Managing the Tabs, since when (the jiggle's clock).
    managing: Option<Instant>,
    /// Browsing templates inline inside the left sidebar (Smoke #11/#12).
    browsing_templates: bool,
    /// Whether the workspace offers a split button / close-pane button here.
    can_split: bool,
    is_split: bool,
    /// What is dragged over the row while managing, and where it would
    /// land.
    row_drag: Option<RowDrag>,
    /// A Tab write the book has not caught up with yet.
    pending: Option<Pending>,
    /// The managed row as it was last drawn, and how many times it has been
    /// arranged differently: a new arrangement slides its Tabs into their
    /// new places ([`dr_ui::components::reorder::Glide`]).
    arrangement: Vec<RowItem>,
    arranged: u64,
    /// A Tab just let go, and where its copy in the hand was: it slides from
    /// there into its place.
    landing: Option<(String, Point<Pixels>)>,
    focus: FocusHandle,
    /// The Tab row's own focus, while the keyboard is on it (KB).
    tab_focus: FocusHandle,
    /// How far the Tab row is scrolled sideways: the selected Tab is
    /// brought into view when it changes (2026-12-06).
    tab_scroll: ScrollHandle,
    /// A phone's ways of showing the Tab ([`Self::unfilled_layout_selector`]).
    ways_scroll: ScrollHandle,
    /// The keyboard is to land in the selected Tab's tree once it is drawn
    /// (or on the Tab row, when the Tab shows no tree it walks).
    want_tree_keys: bool,
    /// Pointer-initiated tree landing: focus the tree without painting the
    /// keyboard ring until a key is pressed (2026-12-09).
    want_tree_keys_quiet: bool,
    /// Where the keyboard was when managing began: it goes back there.
    managing_return: Option<FocusHandle>,
    structure: Entity<Structure>,
    /// Whether the filled left sidebar is currently showing `模板结构` rather than `Tab`.
    in_structure: bool,
    filled: bool,
    template_structure: Option<Entity<super::template_structure::Structure>>,
    fill_layouts: BTreeMap<String, FillLayout>,
    /// How each Tab shows its entries while the column is not filled, as
    /// chosen on this device (`tab_fill`).
    unfilled_layouts: BTreeMap<String, UnfilledLayout>,
    /// Whether the window is a phone's.
    phone: bool,
    /// The Tabs a phone shows as their board or islands, the others as
    /// their list or compact index ([`Self::shows_fill`]).
    canvases: BTreeSet<String>,
    /// A Tab's board or islands, with the book they last showed: they catch
    /// up when they are drawn and the book has changed since, never while
    /// they are not and never on a redraw of the same book.
    filled_displays: BTreeMap<String, (TabMount, FillLayout, Rendered, Rc<crate::book::Book>)>,

    /// What a Tab shows while the column is not filled (its key: the mount
    /// and the layout drawing it, [`Sidebar::display_key`]), made the first
    /// time it is selected, with an optional subscription keeping the header
    /// toggle-all state in sync.
    displays: BTreeMap<String, (String, Rendered, Option<Subscription>)>,
    /// What a Tab's tree had folded when the Tab was last switched to
    /// another layout, and what the Tab was mounted on: the list and the
    /// compact index open what the other had open (the grid folds nothing,
    /// so it passes through it).
    kept_folds: BTreeMap<String, (TabMount, BTreeSet<String>)>,
}

impl Sidebar {
    pub fn new(host: PageViewHost, cx: &mut Context<Self>) -> Self {
        Self::new_with_role(host, false, cx)
    }

    pub fn new_secondary(host: PageViewHost, cx: &mut Context<Self>) -> Self {
        Self::new_with_role(host, true, cx)
    }

    fn new_with_role(host: PageViewHost, secondary: bool, cx: &mut Context<Self>) -> Self {
        let owner = cx.entity_id();
        let structure = cx.new(|_| Structure::new(host.clone(), owner));
        Self {
            host,
            secondary,
            selected: None,
            restored: false,
            managing: None,
            browsing_templates: false,
            can_split: false,
            is_split: false,
            row_drag: None,
            pending: None,
            arrangement: Vec::new(),
            arranged: 0,
            landing: None,
            focus: cx.focus_handle(),
            tab_focus: cx.focus_handle(),
            tab_scroll: ScrollHandle::new(),
            ways_scroll: ScrollHandle::new(),
            want_tree_keys: false,
            want_tree_keys_quiet: false,
            managing_return: None,
            structure,
            in_structure: false,
            filled: false,
            template_structure: None,
            fill_layouts: BTreeMap::new(),
            unfilled_layouts: BTreeMap::new(),
            phone: false,
            canvases: BTreeSet::new(),
            filled_displays: BTreeMap::new(),

            displays: BTreeMap::new(),
            kept_folds: BTreeMap::new(),
        }
    }

    fn id_of(&self, base: &str) -> SharedString {
        if self.secondary {
            SharedString::from(format!("sec-{base}"))
        } else {
            SharedString::from(base.to_owned())
        }
    }

    pub fn is_browsing_templates(&self) -> bool {
        self.browsing_templates
    }

    pub fn set_pane_controls(&mut self, can_split: bool, is_split: bool, cx: &mut Context<Self>) {
        if self.can_split != can_split || self.is_split != is_split {
            self.can_split = can_split;
            self.is_split = is_split;
            cx.notify();
        }
    }

    pub fn is_in_structure(&self) -> bool {
        self.in_structure
    }

    /// The 模板结构 view, once the left column has filled into it.
    pub fn template_structure(&self) -> Option<Entity<super::template_structure::Structure>> {
        self.template_structure.clone()
    }

    pub fn enter_structure(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.managing = None;
        self.row_drag = None;
        if self.template_structure.is_none() {
            self.template_structure =
                Some(cx.new(|_| super::template_structure::Structure::new(self.host.clone())));
        }
        if !self.in_structure {
            self.in_structure = true;
            cx.notify();
        }
    }

    /// A new template in the structure's floating panel (`kernel-v5.md`
    /// §9): nothing is stored until the author changes something in it.
    pub fn new_structure_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(structure) = &self.template_structure {
            structure.update(cx, |view, cx| view.new_template(window, cx));
        }
    }

    /// Esc: closes the structure's floating panel or an active filled canvas's
    /// inner overlay (relation mode / sheet / peek). Returns whether one was open.
    pub fn close_structure_panel(&mut self, cx: &mut Context<Self>) -> bool {
        if self.in_structure {
            return self
                .template_structure
                .as_ref()
                .is_some_and(|structure| structure.update(cx, |view, cx| view.close_panel(cx)));
        }
        if self.shows_fill()
            && let Some(id) = self.selected.as_deref()
            && let Some((_, _, part, _)) = self.filled_displays.get(id)
            && let Some(close) = &part.close_panel
        {
            return close(cx);
        }
        false
    }

    pub fn leave_fill(&mut self, cx: &mut Context<Self>) {
        if self.in_structure {
            self.in_structure = false;
            if let Some(structure) = &self.template_structure {
                structure.update(cx, |view, cx| view.dismiss_editor(cx));
            }
            cx.notify();
        }
    }

    pub(crate) fn sync_fill(
        &mut self,
        filled: bool,
        layouts: &BTreeMap<String, FillLayout>,
        unfilled: &BTreeMap<String, UnfilledLayout>,
        canvases: &BTreeSet<String>,
        cx: &mut Context<Self>,
    ) {
        let phone = dr_ui::touch::is_phone(cx);
        if self.filled != filled
            || self.phone != phone
            || &self.fill_layouts != layouts
            || &self.unfilled_layouts != unfilled
            || &self.canvases != canvases
        {
            self.filled = filled;
            self.phone = phone;
            self.fill_layouts = layouts.clone();
            self.unfilled_layouts = unfilled.clone();
            self.canvases = canvases.clone();
            cx.notify();
        }
    }

    /// Whether the selected Tab shows its board or islands, not its list or
    /// compact index: while the column is filled, and on a phone whenever
    /// the author switched it to them, however wide the column stands (the
    /// author, 2026-12-31: 「左栏的看板和岛屿也可以和列表紧凑放在一起。也
    /// 不区分铺满态。」).
    fn shows_fill(&self) -> bool {
        if self.phone {
            let on = |id: &String| self.canvases.contains(id);
            self.selected.as_ref().is_some_and(on)
        } else {
            self.filled
        }
    }

    /// The `display` of the entry a Tab is mounted on (none for the root or
    /// the book).
    fn mount_display(&self, tab: &ProjectTab) -> Option<&str> {
        let TabMount::Entry { entry } = &tab.mount else {
            return None;
        };
        self.host
            .book
            .v3()
            .and_then(|book| book.levels.get(entry))
            .map(|level| level.settings.display.as_str())
    }

    fn fill_layout(&self, tab: &ProjectTab) -> FillLayout {
        self.fill_layouts.get(&tab.id).copied().unwrap_or_else(|| {
            self.mount_display(tab)
                .map_or_else(FillLayout::default, FillLayout::default_for)
        })
    }

    /// The trees a Tab on `mount` offers. A phone's book Tab has the compact
    /// index too: it is what the Tab shows before it is ever switched.
    fn trees(&self, mount: &TabMount) -> &'static [UnfilledLayout] {
        if self.phone {
            &UnfilledLayout::ALL
        } else {
            UnfilledLayout::offered(mount)
        }
    }

    /// How the Tab shows its entries while the column is not filled: as
    /// chosen on this device, else as its entry's `display` gives.
    pub fn unfilled_layout(&self, tab: &ProjectTab) -> UnfilledLayout {
        let offered = self.trees(&tab.mount);
        self.unfilled_layouts
            .get(&tab.id)
            .copied()
            .filter(|layout| offered.contains(layout))
            .unwrap_or_else(|| {
                self.mount_display(tab)
                    .map_or_else(UnfilledLayout::default, UnfilledLayout::default_for)
            })
    }

    pub fn shows_canvas(&self, tab: &str, layout: FillLayout) -> bool {
        self.shows_fill()
            && !self.in_structure
            && !self.is_managing()
            && self.selected.as_deref() == Some(tab)
            && self
                .tabs()
                .iter()
                .find(|candidate| candidate.id == tab)
                .is_some_and(|candidate| self.fill_layout(candidate) == layout)
    }

    pub fn choose_fill_layout(&mut self, layout: FillLayout, cx: &mut Context<Self>) {
        let Some(tab) = self.selected.clone() else {
            return;
        };
        self.fill_layouts.insert(tab.clone(), layout);
        let phone = self.phone;
        if phone {
            self.canvases.insert(tab.clone());
        }
        let _ = self.host.workspace.update(cx, |ws, cx| {
            if phone {
                ws.set_tab_canvas(&tab, true, cx);
            }
            ws.set_tab_fill_layout(tab, layout, cx);
        });
        cx.notify();
    }

    /// Shows the selected Tab's entries as `layout` while the column is not
    /// filled; this device remembers it for the Tab.
    pub fn choose_unfilled_layout(&mut self, layout: UnfilledLayout, cx: &mut Context<Self>) {
        let Some(tab) = self
            .selected
            .as_ref()
            .and_then(|id| self.tabs().into_iter().find(|t| &t.id == id))
        else {
            return;
        };
        if !self.trees(&tab.mount).contains(&layout) {
            return;
        }
        if let Some(folds) = self
            .displays
            .get(&tab.id)
            .and_then(|(_, part, _)| part.folds.as_ref())
        {
            let folded = (folds.read)(cx);
            self.kept_folds
                .insert(tab.id.clone(), (tab.mount.clone(), folded));
        }
        self.unfilled_layouts.insert(tab.id.clone(), layout);
        self.canvases.remove(&tab.id);
        let _ = self.host.workspace.update(cx, |ws, cx| {
            ws.set_tab_canvas(&tab.id, false, cx);
            ws.set_tab_unfilled_layout(tab.id.clone(), layout, cx);
        });
        cx.notify();
    }

    pub fn sync(&mut self, host: PageViewHost, cx: &mut Context<Self>) {
        let previous = self.selected.clone();
        if self.host.book_id != host.book_id {
            self.selected = None;
            self.restored = false;
            self.managing = None;
            self.row_drag = None;
            self.pending = None;
            self.in_structure = false;
            self.displays.clear();
            self.kept_folds.clear();
            self.filled_displays.clear();
            self.template_structure = None;
        }
        let changed = !Rc::ptr_eq(&self.host.book, &host.book);
        self.host = host;
        self.structure
            .update(cx, |s, cx| s.sync(self.host.clone(), cx));
        let tabs = self.tab_ids();
        if !self.restored
            && let Some(v) = self.host.book.v3()
        {
            if self.secondary {
                // Secondary pane defaults to the next tab after the stored one
                // so two panes immediately display distinct views.
                let primary = v.stored_tab.as_deref();
                self.selected = tabs
                    .iter()
                    .find(|id| Some(id.as_str()) != primary)
                    .or_else(|| tabs.first())
                    .cloned();
            } else {
                // Where the project was left (on any device); a Tab that is
                // gone since goes to the first Tab, never having chosen one to
                // 「全部」 (Tab prototype, 2026-11-15).
                self.selected = match v.stored_tab.clone() {
                    Some(id) if tabs.contains(&id) => Some(id),
                    Some(_) => tabs.first().cloned(),
                    None => self.root_tab(),
                };
            }
            self.restored = true;
        }
        if !self.selected.as_ref().is_some_and(|id| tabs.contains(id)) {
            self.selected = tabs.first().cloned();
        }
        if changed {
            if let Some(structure) = &self.template_structure {
                structure.update(cx, |view, cx| view.refresh(self.host.book.clone(), cx));
            }
            let keys: BTreeMap<String, String> = self
                .tabs()
                .iter()
                .filter_map(|tab| Some((tab.id.clone(), self.display_key(tab)?)))
                .collect();
            self.displays
                .retain(|id, (key, _, _)| keys.get(id) == Some(key));
            self.filled_displays.retain(|id, _| tabs.contains(id));
            // Only a new book snapshot refreshes what the Tabs show: the
            // column redraws every frame, and a refresh sorts the whole list
            // and may read update times (T9 review). A filled Tab's view
            // catches up in `filled_body` instead: only while it is shown,
            // and outside the workspace's update (a canvas may write the
            // workspace's book memory as it refreshes).
            for part in self.displays.values().map(|(_, part, _)| part) {
                if let Some(refresh) = &part.refresh {
                    refresh(self.host.book.clone(), cx);
                }
            }
        }
        if changed || self.selected != previous {
            cx.notify();
        }
    }
    /// Where an entry made now lives by default (the 「新建」 page, r1204):
    /// in the entry the selected Tab is mounted on, when it is a level;
    /// `None` is the outermost (「全部」, a view's or the book's Tab, or a
    /// Tab on an entry whose 「层级」 is off).
    pub fn new_entry_home(&self) -> Option<String> {
        let v = self.host.book.v3()?;
        let tab = self
            .selected
            .as_ref()
            .and_then(|id| v.project.tabs.iter().find(|t| &t.id == id))?;
        match &tab.mount {
            TabMount::Entry { entry } if v.entry(entry).is_some_and(|e| e.level) => {
                Some(entry.clone())
            }
            _ => None,
        }
    }

    /// The project's Tabs, in order.
    pub fn tabs(&self) -> Vec<ProjectTab> {
        self.host
            .book
            .v3()
            .map(|v| v.project.tabs.clone())
            .unwrap_or_default()
    }
    fn tab_ids(&self) -> Vec<String> {
        self.tabs().into_iter().map(|t| t.id).collect()
    }
    /// The Tab on the root (「全部」).
    fn root_tab(&self) -> Option<String> {
        self.tabs()
            .into_iter()
            .find(|t| t.mount == TabMount::Root)
            .map(|t| t.id)
    }
    /// What a Tab is called: the name of what it is mounted on.
    fn name(&self, tab: &ProjectTab, cx: &App) -> SharedString {
        match self.host.book.v3() {
            Some(v) => tabs::tab_name(v, tab, cx),
            None => SharedString::default(),
        }
    }
    /// Selects the Tab `id`; the project remembers it for every device.
    pub fn choose(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.tab_ids().iter().any(|tab| tab == id) {
            return;
        }
        self.selected = Some(id.into());
        self.browsing_templates = false;
        self.leave_fill(cx);
        self.restored = true;
        if !self.secondary {
            let stored = self
                .host
                .book
                .v3()
                .and_then(|v| v.project.selected_tab.clone());
            if stored.as_deref() != Some(id) {
                tabs::write(&self.host, "tab.select", json!({ "id": id }), |_, _| {}, cx);
            }
        }
        cx.notify();
    }
    /// Selects the Tab with this id, or the Tab mounted on the entry `id`
    /// (the debug bridge's `select`, and tests).
    pub fn select(&mut self, id: &str, cx: &mut Context<Self>) {
        let found = self.tabs().into_iter().find(|tab| {
            tab.id == id || matches!(&tab.mount, TabMount::Entry { entry } if entry == id)
        });
        if let Some(tab) = found {
            self.choose(&tab.id, cx);
        }
    }
    /// The display a Tab shows while the column is not filled, keyed by
    /// what it is mounted on and the layout drawing it (none for the book's
    /// list, which is no display of its own).
    fn display_key(&self, tab: &ProjectTab) -> Option<String> {
        let v = self.host.book.v3()?;
        let kind = self.unfilled_layout(tab).kind();
        match &tab.mount {
            TabMount::Root => Some(format!("root:{kind}")),
            TabMount::Book if self.unfilled_layout(tab) != UnfilledLayout::List => {
                Some(format!("book:{kind}"))
            }
            TabMount::Entry { entry } if !tabs::is_gone(v, &tab.mount) => {
                v.levels.get(entry)?;
                Some(format!("entry:{entry}:{kind}"))
            }
            _ => None,
        }
    }
    pub fn state(&self, cx: &App) -> Value {
        let v = self.host.book.v3();
        let tabs: Vec<Value> = self
            .tabs()
            .iter()
            .map(|tab| {
                json!({
                    "id": tab.id, "name": self.name(tab, cx), "mount": tab.mount,
                    "gone": v.is_some_and(|v| tabs::is_gone(v, &tab.mount)),
                    "root": tab.mount == TabMount::Root,
                })
            })
            .collect();
        let selected = self
            .selected
            .as_ref()
            .and_then(|id| self.tabs().into_iter().find(|t| &t.id == id));
        let entry = selected.as_ref().and_then(|t| match &t.mount {
            TabMount::Entry { entry } => Some(entry.clone()),
            _ => None,
        });
        let display = match selected.as_ref().map(|t| &t.mount) {
            Some(TabMount::Root) => Some("list".to_owned()),
            Some(TabMount::Entry { entry }) => v
                .and_then(|v| v.levels.get(entry))
                .map(|l| l.settings.display.clone()),
            _ => None,
        };
        // The selected Tab's 「最近删除」: how many entries, and its rows of
        // their own (`trash`).
        let trash = selected
            .as_ref()
            .zip(v)
            .filter(|(tab, v)| !tabs::is_gone(v, &tab.mount))
            .and_then(|(tab, v)| {
                super::trash::section(v, &tab.mount, &Default::default()).map(|(count, rows)| {
                    json!({
                        "count": count,
                        "rows": rows.iter().map(|r| r.id.clone()).collect::<Vec<_>>(),
                    })
                })
            });
        json!({
            "tabs": tabs,
            "selected": self.selected,
            "entry": entry,
            "display": display,
            "trash": trash,
            "managing": self.managing.is_some(),
            "filled": self.filled,
            "templateStructure": self.in_structure,
            "structureView": self.template_structure.as_ref().filter(|_| self.in_structure)
                .map(|view| view.read(cx).state()),
            "fillLayout": selected.as_ref().filter(|_| self.shows_fill() && !self.in_structure)
                .map(|tab| self.fill_layout(tab)),
            "unfilledLayout": selected.as_ref().filter(|_| !self.shows_fill() && !self.in_structure)
                .map(|tab| self.unfilled_layout(tab)),

            "slot": self.row_drag.as_ref().and_then(|d| d.slot),
            "dragging": self.row_drag.as_ref().and_then(|d| d.tab.clone()),
            "structure": self.managing.map(|_| self.structure.read(cx).state()),
            "registered": self.selected.as_ref().is_some_and(|id| self.displays.contains_key(id)),
            "templates": v.map(|v| v.templates.iter().filter(|t| t.deleted_at.is_none()).map(|t| &t.id).collect::<Vec<_>>()).unwrap_or_default()
        })
    }

    // Managing.

    pub fn is_managing(&self) -> bool {
        self.managing.is_some()
    }
    /// Turns managing on (the column takes the keyboard, for Esc) or off.
    /// Off, the keyboard goes back to where it was when managing began (the
    /// tree's row, the Tab row or the page).
    pub fn set_managing(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if on == self.managing.is_some() {
            return;
        }
        self.managing = on.then(anim::now);
        self.row_drag = None;
        if on {
            self.structure.update(cx, |s, cx| s.reset(cx));
            self.managing_return = window.focused(cx).filter(|f| *f != self.focus);
            window.focus(&self.focus, cx);
        } else if let Some(back) = self.managing_return.take()
            && self.focus.is_focused(window)
        {
            window.focus(&back, cx);
        }
        cx.notify();
    }

    // The keyboard (KB).

    /// Whether the keyboard is anywhere in the column: its tree, its Tab
    /// row, a row's card, or the column itself (while managing).
    pub fn has_keyboard(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
    }

    /// Whether the keyboard is in what the column draws only while it
    /// fills: the Tab's filled layout or the template structure. Not the
    /// Tab row, nor the column itself (managing), which stay drawn; nor
    /// anything on a phone, whose column shows the same at either width.
    pub fn fill_has_keyboard(&self, window: &Window, cx: &App) -> bool {
        self.filled
            && !self.phone
            && self.managing.is_none()
            && self.has_keyboard(window, cx)
            && !self.focus.is_focused(window)
            && !self.tabs_have_keyboard(window)
    }

    /// What the selected Tab shows in the column as it usually is (not
    /// filled), once made: a tree's view (tests, the debug bridge).
    pub fn shown_display(&self) -> Option<AnyView> {
        let id = self.selected.as_ref()?;
        self.displays.get(id).map(|(_, part, _)| part.view.clone())
    }

    /// Whether the keyboard is on the Tab row.
    pub fn tabs_have_keyboard(&self, window: &Window) -> bool {
        self.tab_focus.is_focused(window)
    }

    /// ⌘⇧L: the selected Tab's tree takes the keyboard once drawn, or the
    /// Tab row when the Tab shows no tree the keyboard walks. Nothing while
    /// managing or filled.
    pub fn take_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.managing.is_some() || self.filled || self.in_structure {
            return;
        }
        let _ = window;
        self.want_tree_keys = true;
        cx.notify();
    }

    /// The keyboard onto the Tab row (from the tree's first row, ↑).
    pub fn keyboard_to_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.managing.is_some() || self.filled {
            return;
        }
        window.focus(&self.tab_focus, cx);
        cx.notify();
    }

    /// Where the keyboard is in the column, for the debug bridge: `tabs`,
    /// `tree` (with the selected Tab's own reading of its row), `column`
    /// (managing) or nothing.
    pub fn keyboard_state(&self, window: &Window, cx: &App) -> Value {
        let tree = self
            .selected
            .as_ref()
            .and_then(|id| self.displays.get(id))
            .and_then(|(_, part, _)| part.keyboard_state.as_ref())
            .map(|state| state(window, cx));
        let place = if self.tab_focus.is_focused(window) {
            Some("tabs")
        } else if tree
            .as_ref()
            .is_some_and(|t| t["focused"].as_bool() == Some(true))
        {
            Some("tree")
        } else if self.has_keyboard(window, cx) {
            Some("column")
        } else {
            None
        };
        json!({ "in": place, "tree": tree })
    }

    /// The selected Tab's tree takes the keyboard now, if it walks one;
    /// else the Tab row does.
    fn land_keyboard(&mut self, quiet: bool, window: &mut Window, cx: &mut Context<Self>) {
        let part = self
            .selected
            .as_ref()
            .filter(|_| !self.shows_fill())
            .and_then(|id| self.displays.get(id))
            .map(|(_, part, _)| part);
        let land = if quiet {
            part.and_then(|p| p.land_quiet.clone().or_else(|| p.land.clone()))
        } else {
            part.and_then(|p| p.land.clone())
        };
        match land {
            Some(land) => {
                // Outside this view's update: the tree reads the workspace.
                window.defer(cx, move |window, cx| land(window, cx));
            }
            None => window.focus(&self.tab_focus, cx),
        }
    }

    /// The Tab row's keys (KB).
    fn tab_key(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.tab_ids();
        let Some(at) = self
            .selected
            .as_ref()
            .and_then(|id| ids.iter().position(|t| t == id))
        else {
            return;
        };
        let next = at as isize + step;
        if next < 0 || next as usize >= ids.len() {
            return;
        }
        let id = ids[next as usize].clone();
        self.choose(&id, cx);
        window.focus(&self.tab_focus, cx);
    }

    // Tab writes.

    /// Adds a Tab on `mount` so that it lands at `index` in the row.
    pub fn add_at(&mut self, mount: TabMount, index: usize, cx: &mut Context<Self>) {
        let tabs = self.tabs();
        if tabs.iter().any(|t| t.mount == mount) {
            return;
        }
        let place = match tabs.get(index) {
            Some(next) => json!({ "before": next.id }),
            None => json!("last"),
        };
        tabs::write(
            &self.host,
            "tab.put",
            json!({ "mount": mount, "place": place }),
            |_, _| {},
            cx,
        );
    }
    /// Moves `tab` so that it lands at `index` in the row (counted with it
    /// still in its place).
    pub fn move_to(&mut self, tab: &str, index: usize, cx: &mut Context<Self>) {
        let tabs = self.tabs();
        let Some(from) = tabs.iter().position(|t| t.id == tab) else {
            return;
        };
        if index == from || index == from + 1 {
            return;
        }
        let place = match tabs.get(index) {
            Some(next) => json!({ "before": next.id }),
            None => json!("last"),
        };
        tabs::write(
            &self.host,
            "tab.move",
            json!({ "id": tab, "place": place }),
            |_, _| {},
            cx,
        );
    }
    /// Removes a Tab (not what it is mounted on). 「全部」 stays.
    pub fn remove(&mut self, tab: &str, cx: &mut Context<Self>) {
        if self.root_tab().as_deref() == Some(tab) {
            return;
        }
        tabs::write(
            &self.host,
            "tab.remove",
            json!({ "id": tab }),
            |_, _| {},
            cx,
        );
    }
    /// A gone Tab's 「去掉这个 Tab」: removes it and goes back to the first
    /// Tab.
    pub fn remove_gone(&mut self, tab: &str, cx: &mut Context<Self>) {
        self.remove(tab, cx);
        if let Some(first) = self.tab_ids().into_iter().find(|id| id != tab) {
            self.choose(&first, cx);
        }
    }

    // Dragging over the row.

    /// Where in the row a drop at `at` lands: before the first Tab it is
    /// above or to the left of the middle of, else at the end.
    pub fn index_at(rects: &[Option<Bounds<Pixels>>], at: Point<Pixels>) -> usize {
        for (i, rect) in rects.iter().enumerate() {
            let Some(rect) = rect else {
                continue;
            };
            if at.y < rect.top() || (at.y <= rect.bottom() && at.x < rect.center().x) {
                return i;
            }
        }
        rects.len()
    }
    /// Where what is dragged lands with the hand at `at` (`inside` the row
    /// or not), the Tab in the hand having been at `from`: [`Self::index_at`]
    /// on the row as it was drawn when the drag began. The Tab's own place
    /// is one answer, `from`, whether the hand is over its first half, its
    /// second or the next Tab's first, and off the row it is home. A row of
    /// the structure off the row lands nowhere.
    pub fn landing_at(
        rects: &[Option<Bounds<Pixels>>],
        from: Option<usize>,
        at: Point<Pixels>,
        inside: bool,
    ) -> Option<usize> {
        if !inside {
            return from;
        }
        let i = Self::index_at(rects, at);
        Some(match from {
            Some(from) if i == from + 1 => from,
            _ => i,
        })
    }
    /// The hand moved to `at` (`inside` the row or not). The first move of a
    /// drag takes the row as it was last drawn (`drawn`: each Tab and where
    /// it was) as the places to land against; then where it would land
    /// follows the hand. A Tab in the hand is home whenever the hand is off
    /// the row or over its own place (either half of it, or the left half
    /// of the next): dropped there, nothing moves.
    fn drag_moved(
        &mut self,
        inside: bool,
        at: Point<Pixels>,
        drawn: &[(String, Option<Bounds<Pixels>>)],
        tab: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let started = self.row_drag.is_none();
        let drag = self.row_drag.get_or_insert_with(|| {
            let (ids, rects): (Vec<_>, Vec<_>) = drawn.iter().cloned().unzip();
            let own = tab
                .and_then(|tab| ids.iter().position(|id| id == tab))
                .and_then(|i| rects[i]);
            RowDrag {
                tab: tab.map(str::to_owned),
                ids,
                rects,
                grab: own.map_or_else(Point::default, |r| at - r.origin),
                width: own.map_or(SLOT_WIDTH, |r| f32::from(r.size.width)),
                slot: None,
            }
        });
        let slot = Self::landing_at(&drag.rects, drag.from(), at, inside);
        if started || slot != drag.slot {
            drag.slot = slot;
            cx.notify();
        }
    }

    /// The Tab in the hand was let go over the row: it moves to where the
    /// gap is (nothing is written when that is its own place), and slides
    /// there from where its copy in the hand was.
    fn drop_tab(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(drag) = self.row_drag.take() else {
            return;
        };
        let Some(tab) = drag.tab.clone() else {
            return;
        };
        self.landing = Some((tab.clone(), window.mouse_position() - drag.grab));
        if drag.slot.is_some() && !drag.at_home() {
            let before = drag.before();
            let was = self.tab_ids();
            let order = reordered(&was, &tab, before.as_deref());
            self.pending = Some(Pending {
                was,
                order,
                gap: None,
            });
            let place = match &before {
                Some(next) => json!({ "before": next }),
                None => json!("last"),
            };
            self.write_pending("tab.move", json!({ "id": tab, "place": place }), cx);
        }
        cx.notify();
    }

    /// A row of the structure was let go over the row: a Tab on it where the
    /// gap is, the gap held open until the book has it.
    fn drop_mount(&mut self, mount: TabMount, cx: &mut Context<Self>) {
        let drag = self.row_drag.take();
        let tabs = self.tabs();
        if tabs.iter().any(|t| t.mount == mount) {
            cx.notify();
            return;
        }
        let before = drag.as_ref().and_then(RowDrag::before);
        let width = drag.as_ref().map_or(SLOT_WIDTH, |d| d.width);
        self.pending = Some(Pending {
            was: tabs.into_iter().map(|t| t.id).collect(),
            order: self.tab_ids(),
            gap: Some((before.clone(), width)),
        });
        let place = match &before {
            Some(next) => json!({ "before": next }),
            None => json!("last"),
        };
        self.write_pending("tab.put", json!({ "mount": mount, "place": place }), cx);
        cx.notify();
    }

    /// Writes what [`Self::pending`] shows early; refused, the row shows
    /// the book again.
    fn write_pending(&self, command: &'static str, input: Value, cx: &mut Context<Self>) {
        let me = cx.entity().downgrade();
        tabs::write_or(
            &self.host,
            command,
            input,
            |_, _| {},
            move |cx| {
                let _ = me.update(cx, |this, cx| {
                    this.pending = None;
                    cx.notify();
                });
            },
            cx,
        );
    }

    // Drawing.

    /// The manage button at the row's end, pressed while managing.
    fn manage_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let sel = self.id_of("v3-tab-manage");
        div()
            .debug_selector(move || sel.to_string())
            .flex_none()
            .child(
                IconButton::new(self.id_of("v3-tab-manage"), Icon::Bridges)
                    .label(t(cx, keys::v3_tabs::MANAGE))
                    .selected(self.managing.is_some())
                    .on_click(cx.listener(|this, _, window, cx| {
                        let on = this.managing.is_none();
                        this.set_managing(on, window, cx);
                    })),
            )
            .into_any_element()
    }

    /// The row as it usually is: the Tabs, scrolling sideways, and the
    /// manage button.
    fn tab_row(
        &mut self,
        mut controls: Option<AnyElement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(v) = self.host.book.v3() else {
            return div().into_any_element();
        };
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let room = theme.density.column();
        // The keyboard walks the row only in the column as it usually is.
        let keyed = !self.filled && !self.in_structure;
        let on_row = keyed && self.tab_focus.is_focused(window);
        let tabs = v.project.tabs.clone();
        let labels: Vec<SharedString> = tabs.iter().map(|t| self.name(t, cx)).collect();
        let selected = if self.in_structure || self.browsing_templates {
            tabs.len()
        } else {
            self.selected
                .as_ref()
                .and_then(|id| tabs.iter().position(|t| &t.id == id))
                .unwrap_or(0)
        };
        let faint: Vec<usize> = tabs
            .iter()
            .enumerate()
            .filter(|(_, tab)| tabs::is_gone(v, &tab.mount))
            .map(|(i, _)| i)
            .collect();
        let ids: Vec<String> = tabs.iter().map(|t| t.id.clone()).collect();
        let weak = cx.entity().downgrade();
        let split_btn = (self.can_split && !self.filled && !self.secondary).then(|| {
            let ws = self.host.workspace.clone();
            Button::new(
                self.id_of("v3-left-split"),
                t(cx, keys::sidebar_layout::SPLIT),
            )
            .text()
            .small()
            .on_click(move |_, _, cx| {
                let _ = ws.update(cx, |ws, cx| {
                    ws.left.panes.split(&crate::workspace::LeftTab::ORDER);
                    cx.notify();
                });
            })
        });
        let close_pane_btn = (self.is_split && !self.filled && self.secondary).then(|| {
            let ws = self.host.workspace.clone();
            IconButton::new(self.id_of("v3-left-close-pane"), Icon::Close)
                .label(t(cx, keys::common::CLOSE))
                .on_click(move |_, _, cx| {
                    let _ = ws.update(cx, |ws, cx| {
                        ws.left.panes.close_pane(crate::panes::PaneId::Secondary);
                        cx.notify();
                    });
                })
        });
        let touch = theme.touch();
        // Under a finger the row is the Tabs' own, a finger high, and what a
        // filled column is laid out by has the line below it.
        let below = if touch { controls.take() } else { None };
        // The paper is not pushed by a finger that slides the Tabs, as long
        // as there are more of them than the row shows.
        let sliding = touch.then(|| Sliding::of(&self.tab_scroll));
        let row =
            div()
                .id(self.id_of("v3-tab-row"))
                .debug_selector({
                    let sel = self.id_of("v3-tab-row");
                    move || sel.to_string()
                })
                .when(touch, |el| el.h(px(theme.scale.row_height)))
                .when(keyed, |el| {
                    el.track_focus(&self.tab_focus)
                        .key_context(crate::keymap::LEFT_TABS)
                        // A press on a Tab or the manage button leaves the
                        // keyboard where it was (the prototype): no focus here.
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .on_action(cx.listener(|this, _: &left::Left, window, cx| {
                            this.tab_key(-1, window, cx)
                        }))
                        .on_action(cx.listener(|this, _: &left::Right, window, cx| {
                            this.tab_key(1, window, cx)
                        }))
                        .on_action(cx.listener(|this, _: &left::Down, _, cx| {
                            this.want_tree_keys = true;
                            cx.notify();
                        }))
                        .on_action(cx.listener(|this, _: &left::Back, window, cx| {
                            let ws = this.host.workspace.clone();
                            let layer = ws
                                .upgrade()
                                .is_some_and(|ws| ws.read(cx).top_layer().is_some());
                            if layer {
                                cx.propagate();
                                return;
                            }
                            let _ = ws.update(cx, |ws, cx| ws.keyboard_to_page(window, cx));
                        }))
                })
                .flex_shrink_0()
                .px(px(8.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(
                    // Keep the Tabs strip and its manage button paired on the left
                    // so filling the column leaves the manage button right beside
                    // the Tabs instead of jumping past the Board/Islands switch
                    // (2026-12-09).
                    div()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0))
                        .children(sliding.as_ref().and_then(Sliding::pan))
                        .child(
                            // A row, not a block: a block stretches the Tabs to the
                            // strip's width, so nothing would be left over to scroll.
                            scroll_x(self.id_of("v3-tab-strip"), cx)
                                .debug_selector({
                                    let sel = self.id_of("v3-tab-strip");
                                    move || sel.to_string()
                                })
                                .flex_initial()
                                .min_w_0()
                                .flex()
                                .flex_row()
                                .items_center()
                                // A finger that goes up or down slides nothing.
                                .when(touch, |el| el.restrict_scroll_to_axis())
                                .track_scroll(&self.tab_scroll)
                                .child(
                                    // Pushed over as the right column's Tabs are
                                    // (2026-12-04), not on the 520 ms spring. The
                                    // selected Tab scrolls into view when it changes
                                    // (a click, ← →, the 「新建」 page's new entry).
                                    Segmented::new(self.id_of("v3-level-tabs"), labels, selected)
                                        .panel_tabs()
                                        // 界面紧凑度 (r1206).
                                        .shorter(room.tab_less)
                                        .pad_x(room.tab_pad)
                                        .reveal_in(self.tab_scroll.clone())
                                        .faint(faint)
                                        .keyboard(on_row.then_some(selected))
                                        .on_change(move |index, window, cx| {
                                            let _ = weak.update(cx, |this, cx| {
                                                if let Some(id) = ids.get(index) {
                                                    // The keyboard in the tree goes on
                                                    // into the new Tab's tree.
                                                    let in_tree = this.managing.is_none()
                                                        && this.has_keyboard(window, cx)
                                                        && !this.tab_focus.is_focused(window);
                                                    this.choose(id, cx);
                                                    if in_tree {
                                                        this.want_tree_keys = true;
                                                        this.want_tree_keys_quiet = true;
                                                    }
                                                }
                                            });
                                        }),
                                ),
                        )
                        // More Tabs than the row shows go out before the
                        // button, not cut by it.
                        .children(sliding.map(|row| row.end(&theme, -4.0)))
                        .child(self.manage_button(cx)),
                )
                // Smoke #6/#10: clearly separate fill layout switcher from project tabs.
                .children(controls.map(|controls| {
                    let controls_sel = self.id_of("v5-left-fill-controls");
                    div()
                        .id(controls_sel.clone())
                        .debug_selector(move || controls_sel.to_string())
                        .flex_none()
                        .max_w(relative(0.67))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(div().w(px(0.5)).h(px(16.0)).bg(p.local_hairline()))
                        .child(
                            scroll_x(self.id_of("v5-fill-layout-scroll"), cx)
                                .px(px(3.0))
                                .py(px(1.0))
                                .rounded(px(radius::SM))
                                .bg(p.page.alpha(0.65))
                                .border(px(0.5))
                                .border_color(p.subtle_hairline())
                                .child(controls),
                        )
                }))
                .children(split_btn)
                .children(close_pane_btn)
                // What is below may still coast from a flick.
                .when(touch, |el| el.relative().child(dr_ui::touch::fixed()));
        let Some(below) = below else {
            return row.into_any_element();
        };
        let controls_sel = self.id_of("v5-left-fill-controls");
        div()
            .flex_none()
            .flex()
            .flex_col()
            .child(row)
            .child(
                div()
                    .id(controls_sel.clone())
                    .debug_selector(move || controls_sel.to_string())
                    .h(px(theme.scale.row_height))
                    .px(px(8.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .relative()
                    .child(below)
                    .child(dr_ui::touch::fixed()),
            )
            .into_any_element()
    }

    /// What the managed row shows, in order: the book's Tabs (or the order a
    /// write on its way will give them), without the Tab in the hand, and
    /// the gap where what is dragged would land.
    fn row_items(&mut self) -> Vec<RowItem> {
        let ids = self.tab_ids();
        if self.pending.as_ref().is_some_and(|p| p.was != ids) {
            // The book has it now (or someone else wrote first).
            self.pending = None;
        }
        let order = match &self.pending {
            Some(p) => p.order.clone(),
            None => ids,
        };
        let gap = match (&self.row_drag, &self.pending) {
            (Some(d), _) => d.slot.map(|_| (d.before(), d.width)),
            (None, Some(p)) => p.gap.clone(),
            (None, None) => None,
        };
        let hand = self.row_drag.as_ref().and_then(|d| d.tab.clone());
        let mut items = Vec::with_capacity(order.len() + 1);
        let mut gap_left = gap;
        for id in order {
            if let Some((Some(before), width)) = &gap_left
                && *before == id
            {
                items.push(RowItem::Gap(*width));
                gap_left = None;
            }
            if hand.as_ref() != Some(&id) {
                items.push(RowItem::Tab(id));
            }
        }
        if let Some((_, width)) = gap_left {
            items.push(RowItem::Gap(width));
        }
        items
    }

    /// The row while managing: every Tab, wrapped onto as many lines as it
    /// takes, jiggling; a remove badge on each but 「全部」; dragging along
    /// the row reorders, and a row of the structure dropped on it adds a
    /// Tab. What is dragged opens a gap where it would land, outlined in the
    /// drop line's colour; the others make way, sliding on the reorder's
    /// spring; a Tab taken off the row keeps its own gap open (let go
    /// there, or anywhere off the row, nothing moves); let go, it slides in
    /// from where its copy in the hand was.
    fn managed_row(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let book = self.host.book.clone();
        let Some(v) = book.v3() else {
            return div().into_any_element();
        };
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let s = theme.scale;
        // Under a finger a Tab and its 「×」 are big enough to hit.
        let touch = theme.touch();
        let (tab_h, badge_size, cross) = if touch {
            (36.0, 24.0, 11.0)
        } else {
            (26.0, 15.0, 8.0)
        };
        if !cx.has_active_drag()
            && let Some(drag) = self.row_drag.take()
            && let Some(tab) = drag.tab
        {
            // Let go off the row: it springs home.
            self.landing = Some((tab, window.mouse_position() - drag.grab));
        }
        let tabs: BTreeMap<String, ProjectTab> = v
            .project
            .tabs
            .iter()
            .map(|t| (t.id.clone(), t.clone()))
            .collect();
        let items = self.row_items();
        if items != self.arrangement {
            self.arrangement = items.clone();
            self.arranged += 1;
        }
        let arranged = self.arranged;
        let landing = self.landing.take();
        let owner = cx.entity_id();
        let elapsed = self
            .managing
            .map(|since| anim::now().saturating_duration_since(since).as_secs_f32())
            .unwrap_or(0.0);
        let still = theme.reduce_motion;
        let mut probes = Vec::with_capacity(items.len());
        let mut wrap = div()
            .id(self.id_of("v3-tab-wrap"))
            .flex_1()
            .min_w_0()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_x(px(if touch { 12.0 } else { 4.0 }))
            .gap_y(px(if touch { 14.0 } else { 8.0 }))
            // What its first line's 「×」 sticks out by.
            .when(touch, |el| el.pt(px(8.0)));
        // The gap: as wide as what would land there, outlined in the colour
        // the column's other drops draw their line in.
        let slot_id = self.id_of("v3-tab-slot");
        let slot = |width: f32| {
            let selector = slot_id.clone();
            div()
                .id(slot_id.clone())
                .debug_selector(move || selector.to_string())
                .flex_none()
                .w(px(width))
                .h(px(tab_h))
                .rounded(px(radius::SM))
                .border(px(surface::HAIRLINE))
                .border_dashed()
                .border_color(p.accent.alpha(0.55))
        };
        for item in &items {
            let tab = match item {
                RowItem::Gap(width) => {
                    let glide = reorder::use_glide(self.id_of("v3-tab-slot-glide"), window, cx);
                    wrap = wrap.child(reorder::glide(glide, arranged, slot(*width)));
                    continue;
                }
                RowItem::Tab(id) => match tabs.get(id) {
                    Some(tab) => tab,
                    None => continue,
                },
            };
            let bounds =
                overlay::use_bounds(self.id_of(&format!("v3-tab-bounds-{}", tab.id)), window, cx);
            probes.push((tab.id.clone(), bounds.clone()));
            let name = self.name(tab, cx);
            let root = tab.mount == TabMount::Root;
            let on = self.selected.as_ref() == Some(&tab.id);
            let gone = tabs::is_gone(v, &tab.mount);
            // Smoke #7: gentle, unhurried jiggle; still under reduced motion.
            // Its phase goes with the Tab, not with where it is drawn.
            let i = v
                .project
                .tabs
                .iter()
                .position(|t| t.id == tab.id)
                .unwrap_or(0);
            let (dx, dy) = if still {
                (0.0, 0.0)
            } else {
                let period = if i % 3 == 2 { 0.84 } else { 0.72 };
                let side = if i % 2 == 0 { 1.0 } else { -1.0 };
                let a = (elapsed / period * TAU).sin() * side;
                (0.35 * a, 0.15 * (elapsed / period * TAU).cos() * side)
            };
            let id = tab.id.clone();
            let chip_id = self.id_of(&format!("v3-tab-chip-{}", tab.id));
            let chip = div()
                .id(chip_id.clone())
                .debug_selector(move || chip_id.to_string())
                .relative()
                .left(px(dx))
                .top(px(dy))
                .h(px(tab_h))
                .px(px(10.0))
                // Its 「×」 is not over its name.
                .when(touch && !root, |el| el.pr(px(18.0)))
                .flex()
                .items_center()
                .rounded(px(radius::SM))
                .font_role(Role::Structure)
                .type_px(s.secondary, s.line_body)
                .text_color(
                    if gone {
                        p.ink(4)
                    } else if on {
                        p.ink(1)
                    } else {
                        p.ink(3)
                    }
                    .solid(),
                )
                .when(on, |el| {
                    el.bg(p.page.solid())
                        .border(px(0.5))
                        .border_color(p.hairline())
                })
                .role(gpui::Role::RadioButton)
                .aria_label(name.clone())
                .aria_selected(on)
                .cursor_grab()
                .child(name.clone())
                .on_click(cx.listener(move |this, _, _, cx| this.choose(&id, cx)))
                .on_drag(
                    TabDrag {
                        owner,
                        tab: tab.id.clone(),
                        name: name.clone(),
                    },
                    |drag, _, window, cx| {
                        let at = window.mouse_position();
                        cx.new(|_| DraggedPill::new(Pill::new(drag.name.clone()), at))
                    },
                );
            let remove = tab.id.clone();
            let badge = div()
                .id(self.id_of(&format!("v3-tab-remove-{}", tab.id)))
                .debug_selector({
                    let sel = self.id_of(&format!("v3-tab-remove-{}", tab.id));
                    move || sel.to_string()
                })
                .absolute()
                .top(px(-badge_size / 3.0))
                .right(px(-badge_size / 3.0))
                .size(px(badge_size))
                .rounded_full()
                .bg(p.desk.solid())
                .border(px(0.5))
                .border_color(p.ink(1).alpha(0.28))
                .flex()
                .items_center()
                .justify_center()
                .role(gpui::Role::Button)
                .aria_label(t(cx, keys::v3_tabs::REMOVE))
                .cursor_pointer()
                .child(sand::icon(Icon::Close, cross, p.ink(2).solid()))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.remove(&remove, cx);
                }));
            let glide =
                reorder::use_glide(self.id_of(&format!("v3-tab-glide-{}", tab.id)), window, cx);
            let from = landing
                .as_ref()
                .filter(|(landed, _)| *landed == tab.id)
                .map(|(_, at)| *at);
            wrap = wrap.child(
                reorder::glide(
                    glide,
                    arranged,
                    div()
                        .id(self.id_of(&format!("v3-tab-{}", tab.id)))
                        .relative()
                        .flex_none()
                        .child(overlay::probe(bounds))
                        .child(chip)
                        .child(dr_ui::touch::carried())
                        .when(!root, |el| el.child(badge)),
                )
                .from(from),
            );
        }
        let drawn = |probes: &[(String, Entity<Option<Bounds<Pixels>>>)], cx: &App| {
            probes
                .iter()
                .map(|(id, b)| (id.clone(), *b.read(cx)))
                .collect::<Vec<_>>()
        };
        let tab_probes = probes.clone();
        let mount_probes = probes;
        let wrap = wrap
            .on_drag_move::<TabDrag>(cx.listener(move |this, e: &DragMoveEvent<TabDrag>, _, cx| {
                let drag = e.drag(cx);
                if drag.owner != owner {
                    return;
                }
                let tab = drag.tab.clone();
                let drawn = drawn(&tab_probes, cx);
                let inside = e.bounds.contains(&e.event.position);
                this.drag_moved(inside, e.event.position, &drawn, Some(&tab), cx);
            }))
            .on_drag_move::<MountDrag>(cx.listener(
                move |this, e: &DragMoveEvent<MountDrag>, _, cx| {
                    if e.drag(cx).owner != owner {
                        return;
                    }
                    let drawn = drawn(&mount_probes, cx);
                    let inside = e.bounds.contains(&e.event.position);
                    this.drag_moved(inside, e.event.position, &drawn, None, cx);
                },
            ))
            .can_drop(move |value, _, _| {
                value
                    .downcast_ref::<TabDrag>()
                    .is_some_and(|d| d.owner == owner)
                    || value
                        .downcast_ref::<MountDrag>()
                        .is_some_and(|d| d.owner == owner)
            })
            .on_drop(cx.listener(|this, _: &TabDrag, window, cx| {
                this.drop_tab(window, cx);
            }))
            .on_drop(cx.listener(|this, drag: &MountDrag, _, cx| {
                this.drop_mount(drag.mount.clone(), cx);
            }));
        let jiggling = !still;
        div()
            .id(self.id_of("v3-tab-row"))
            .debug_selector({
                let sel = self.id_of("v3-tab-row");
                move || sel.to_string()
            })
            .flex_shrink_0()
            .px(px(8.0))
            .pb(px(4.0))
            .flex()
            .flex_row()
            .items_start()
            .gap(px(4.0))
            .child(wrap)
            .child(self.manage_button(cx))
            .child(
                canvas(
                    |_, _, _| (),
                    move |_, _, window, cx| {
                        if jiggling {
                            anim::keep_going_within(JIGGLE_FRAME, window, cx);
                        }
                    },
                )
                .absolute()
                .size_0(),
            )
            .into_any_element()
    }

    /// The two ways the column as it usually is shows the selected Tab's
    /// entries, 「列表 | 紧凑」 (2026-12-06 作者定), in the Tab's summary line
    /// under the Tab row, where 0.1 switched its element panel between the
    /// compact index and the name list, so the Tab row keeps its room for
    /// the Tabs. The book Tab has one, and no switch.
    ///
    /// On a phone the filled column's two stand beside them, for the half
    /// panel and the filled one alike ([`Self::shows_fill`]).
    fn unfilled_layout_selector(
        &self,
        tab: &ProjectTab,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let offered = self.trees(&tab.mount);
        let fills: &[FillLayout] = if self.phone { &FillLayout::ALL } else { &[] };
        if offered.len() + fills.len() < 2 {
            return None;
        }
        let selected = if self.shows_fill() {
            let current = self.fill_layout(tab);
            let at = fills.iter().position(|layout| *layout == current);
            offered.len() + at.unwrap_or(0)
        } else {
            let current = self.unfilled_layout(tab);
            let at = offered.iter().position(|layout| *layout == current);
            at.unwrap_or(0)
        };
        let labels = offered.iter().map(|layout| layout.label());
        let labels = labels.chain(fills.iter().map(|layout| layout.label()));
        let weak = cx.weak_entity();
        let scroll = self.id_of("v5-tab-unfilled-layout-scroll");
        let selector = scroll.clone();
        let ways = scroll_x(scroll, cx)
            .debug_selector(move || selector.to_string())
            .min_w_0()
            .when(self.phone, |el| el.flex().flex_row())
            .child(
                Segmented::new(
                    self.id_of("v5-tab-unfilled-layout"),
                    labels.map(|label| t(cx, label)),
                    selected,
                )
                .pad_x(6.0)
                .when(self.phone, |el| el.reveal_in(self.ways_scroll.clone()))
                .on_change(move |index, _, cx| {
                    let _ = weak.update(cx, |this, cx| match offered.get(index) {
                        Some(layout) => this.choose_unfilled_layout(*layout, cx),
                        None => this.choose_fill_layout(fills[index - offered.len()], cx),
                    });
                }),
            );
        if !self.phone {
            return Some(ways.into_any_element());
        }
        // Four are more than some languages have the room for on a phone:
        // they slide as the Tabs do, the one that is on in sight.
        let ways = Sliding::row(ways, &self.ways_scroll, &Theme::of(window, cx));
        Some(ways.into_any_element())
    }

    fn fill_layout_selector(&self, tab: ProjectTab, cx: &mut Context<Self>) -> AnyElement {
        let selected = FillLayout::ALL
            .iter()
            .position(|layout| *layout == self.fill_layout(&tab))
            .unwrap_or(0);
        let weak = cx.weak_entity();
        Segmented::new(
            "v5-tab-fill-layout",
            FillLayout::ALL.map(|layout| t(cx, layout.label())),
            selected,
        )
        .report_selected()
        .on_change(move |index, _, cx| {
            let _ = weak.update(cx, |this, cx| {
                this.choose_fill_layout(FillLayout::ALL[index], cx)
            });
        })
        .into_any_element()
    }

    fn filled_body(
        &mut self,
        tab: &ProjectTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let layout = self.fill_layout(tab);
        let book = self.host.book.clone();
        if let Some((mount, saved, display, seen)) = self.filled_displays.get_mut(&tab.id)
            && mount == &tab.mount
            && *saved == layout
        {
            // Caught up only when the book changed since it last showed.
            if !Rc::ptr_eq(seen, &book) {
                *seen = book.clone();
                if let Some(refresh) = &display.refresh {
                    refresh(book, cx);
                }
            }
            return display.view.clone().into_any_element();
        }
        let display = if let Some(kind) = layout.display() {
            let (level, surface) = match &tab.mount {
                TabMount::Entry { entry } => (entry.clone(), DisplaySurface::Sidebar),
                TabMount::Book => (ROOT_LEVEL.into(), DisplaySurface::BookTab),
                _ => (ROOT_LEVEL.into(), DisplaySurface::Sidebar),
            };
            super::level_display_as(
                LevelHost {
                    page: self.host.clone(),
                    level,
                    surface,
                    second: self.secondary,
                },
                kind,
                window,
                cx,
            )
        } else {
            super::tab_canvas(
                TabCanvasHost {
                    page: self.host.clone(),
                    tab: tab.clone(),
                    layout,
                },
                window,
                cx,
            )
        };
        let Some(display) = display else {
            return div().into_any_element();
        };
        let view = display.view.clone();
        self.filled_displays
            .insert(tab.id.clone(), (tab.mount.clone(), layout, display, book));
        view.into_any_element()
    }

    /// What the selected Tab shows.
    fn body(
        &mut self,
        tab: &ProjectTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let book = self.host.book.clone();
        let Some(v) = book.v3() else {
            return div().into_any_element();
        };
        if tabs::is_gone(v, &tab.mount) {
            let text = tf(cx, keys::v3_tabs::GONE, &[("name", &self.name(tab, cx))]);
            let id = tab.id.clone();
            return div()
                .id("v3-tab-gone")
                .p(px(8.0))
                .flex()
                .flex_col()
                .items_start()
                .gap(px(8.0))
                .child(
                    div()
                        .id("v3-tab-gone-text")
                        .role(gpui::Role::Label)
                        .aria_label(text.clone())
                        .child(text),
                )
                .child(
                    Button::new("v3-tab-remove-gone", t(cx, keys::v3_tabs::REMOVE_TAB))
                        .small()
                        .on_click(cx.listener(move |this, _, _, cx| this.remove_gone(&id, cx))),
                )
                .into_any_element();
        }
        if self.shows_fill() {
            return self.filled_body(tab, window, cx);
        }
        match &tab.mount {
            // A Tab on a view is always gone (handled above): a Tab cannot
            // mount a view (DV, 2026-11-16).
            TabMount::View { .. } => div().into_any_element(),
            TabMount::Book if self.unfilled_layout(tab) == UnfilledLayout::List => {
                tabs::book_list(&self.host, window, cx)
            }
            TabMount::Root | TabMount::Entry { .. } | TabMount::Book => {
                let Some(key) = self.display_key(tab) else {
                    return div().into_any_element();
                };
                // Made again when the Tab is switched to another layout.
                if self
                    .displays
                    .get(&tab.id)
                    .is_none_or(|(made, _, _)| made != &key)
                {
                    self.displays.remove(&tab.id);
                    let kind = self.unfilled_layout(tab).kind();
                    let (level, surface) = match &tab.mount {
                        TabMount::Entry { entry } => (entry.clone(), DisplaySurface::Sidebar),
                        TabMount::Book => (ROOT_LEVEL.to_owned(), DisplaySurface::BookTab),
                        _ => (ROOT_LEVEL.to_owned(), DisplaySurface::Sidebar),
                    };
                    let host = LevelHost {
                        page: self.host.clone(),
                        level: level.clone(),
                        surface,
                        second: self.secondary,
                    };
                    if let Some(part) = super::level_display_as(host, kind, window, cx) {
                        if let (Some(folds), Some((mount, folded))) =
                            (&part.folds, self.kept_folds.get(&tab.id))
                            && mount == &tab.mount
                        {
                            (folds.write)(folded.clone(), cx);
                        }
                        let sub = part
                            .observe
                            .as_ref()
                            .zip(part.collapse_all_state.as_ref())
                            .map(|(watch, read_state)| {
                                let me = cx.weak_entity();
                                let read_state = read_state.clone();
                                let last = std::cell::Cell::new(read_state(cx));
                                watch(
                                    cx,
                                    Rc::new(move |cx| {
                                        let next = read_state(cx);
                                        if next != last.get() {
                                            last.set(next);
                                            let _ = me.update(cx, |_, cx| cx.notify());
                                        }
                                    }),
                                )
                            });
                        self.displays.insert(tab.id.clone(), (key, part, sub));
                    } else if level != ROOT_LEVEL {
                        return scroll_y("v3-sidebar-placeholder")
                            .size_full()
                            .child(super::page::placeholder_display(&self.host, &level, cx))
                            .into_any_element();
                    }
                }
                match self.displays.get(&tab.id) {
                    Some((_, part, _)) => part.view.clone().into_any_element(),
                    None => div().into_any_element(),
                }
            }
        }
    }

    /// Inline template browser shown in the left sidebar when 「模板」 is active (Smoke #11/#12).
    fn template_list_body(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(v) = self.host.book.v3() else {
            return div().into_any_element();
        };
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let s = theme.scale;
        let current = self
            .host
            .workspace
            .upgrade()
            .and_then(|ws| ws.read(cx).nav.current().cloned());
        let templates: Vec<_> = v
            .templates
            .iter()
            .filter(|tpl| tpl.deleted_at.is_none())
            .collect();
        let mut list = scroll_y(self.id_of("v5-template-list"))
            .size_full()
            .flex()
            .flex_col()
            .gap(px(2.0));
        for tpl in templates {
            let Ok(tid) = tpl.id.parse::<dr_model::id::EntryTemplateId>() else {
                continue;
            };
            let target = crate::nav::Target::Template(tid);
            let selected = current.as_ref() == Some(&target);
            let count = v
                .entries
                .iter()
                .filter(|e| e.template.as_deref() == Some(tpl.id.as_str()))
                .count();
            let (mark, color) = self.host.book.mark(&target);
            let ws = self.host.workspace.clone();
            let expected_book = self.host.book_id.clone();
            let cell = SandCell::new(
                self.id_of(&format!("v5-tpl-row-{}", tpl.id)),
                tpl.name.clone(),
            )
            .mark(mark)
            .color_opt(color)
            .selected(selected)
            .font(Role::Structure)
            .child(
                div()
                    .flex_none()
                    .font_role(Role::Index)
                    .tabular_nums()
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.muted().solid())
                    .child(count.to_string()),
            )
            .on_click(move |e, _, cx| {
                let how = if e.click_count() > 1 {
                    crate::nav::Open::KEEP
                } else {
                    crate::nav::Open::PREVIEW
                };
                let target = target.clone();
                let _ = ws.update(cx, |ws, cx| {
                    if ws.book_id == expected_book {
                        ws.open(target, how, cx);
                    }
                });
            });
            list = list.child(cell);
        }
        list.into_any_element()
    }

    /// Smoke #11 & #12: plain-text footer.
    /// - Normal mode: 「模板」 alone, at the end (r1204: 「新建条目」 left the
    ///   column for the 「新建」 page the dock's `+` opens; the author's
    ///   prototype 甲, `.foot.end`).
    /// - Template browsing / Template structure mode: template count + 「新建模板」 + 「返回」.
    fn templates(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let count = self.host.book.v3().map_or(0, |book| {
            book.templates
                .iter()
                .filter(|template| template.deleted_at.is_none())
                .count()
        });
        let host = self.host.clone();
        if self.browsing_templates || (self.filled && self.in_structure) {
            let in_structure = self.filled && self.in_structure;
            let ws_new = self.host.workspace.clone();
            let ws_back = self.host.workspace.clone();
            return div()
                .id(self.id_of("v5-template-collection"))
                .flex_none()
                .border_t(px(surface::HAIRLINE))
                .border_color(p.subtle_hairline())
                .px(px(8.0))
                .py(px(6.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .id(self.id_of("v5-template-collection-count"))
                        .debug_selector({
                            let sel = self.id_of("v5-template-collection-count");
                            move || sel.to_string()
                        })
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_role(Role::Index)
                        .tabular_nums()
                        .type_px(theme.scale.caption, theme.scale.line_caption)
                        .text_color(p.ink(3).solid())
                        .child(if in_structure {
                            format!(
                                "{} · {}",
                                t(cx, keys::v5_fill::TEMPLATE_STRUCTURE),
                                tf(cx, keys::v5_fill::TEMPLATE_COUNT, &[("count", &count)])
                            )
                            .into()
                        } else {
                            tf(cx, keys::v5_fill::TEMPLATE_COUNT, &[("count", &count)])
                        }),
                )
                .child(
                    Button::new(
                        self.id_of("v3-new-template"),
                        t(cx, keys::v3_shell::NEW_TEMPLATE),
                    )
                    .text()
                    .small()
                    .disabled(!in_structure && !super::has_template_creator(cx))
                    .on_click(move |_, window, cx| {
                        if in_structure {
                            let _ = ws_new
                                .update(cx, |ws, cx| ws.new_template_in_structure(window, cx));
                        } else {
                            super::create_template(host.clone(), window, cx);
                        }
                    }),
                )
                .child(
                    Button::new(
                        self.id_of("v5-templates-back"),
                        t(cx, keys::shell_ui::BACK_PLAIN),
                    )
                    .text()
                    .small()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.browsing_templates = false;
                        if in_structure {
                            // Once this column is let go of: leaving the
                            // fill reads and updates it.
                            let ws = ws_back.clone();
                            window.defer(cx, move |window, cx| {
                                let _ = ws.update(cx, |ws, cx| {
                                    ws.exit_fill(window, cx);
                                });
                            });
                        }
                        cx.notify();
                    })),
                )
                .into_any_element();
        }
        div()
            .id(self.id_of("v5-template-collection"))
            .flex_none()
            .border_t(px(surface::HAIRLINE))
            .border_color(p.subtle_hairline())
            .px(px(8.0))
            .py(px(6.0))
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.0))
            .child(
                Button::new(
                    self.id_of("v5-templates-plain"),
                    t(cx, keys::shell_ui::TEMPLATES_PLAIN),
                )
                .text()
                .small()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.browsing_templates = true;
                    cx.notify();
                })),
            )
            .into_any_element()
    }
}

impl Render for Sidebar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let book = self.host.book.clone();
        let Some(v) = book.v3() else {
            return div().into_any_element();
        };
        let can_host = self.host.clone();
        let drop_host = self.host.clone();
        let wash = Theme::of(window, cx).palette.page.alpha(0.45);
        let mut content = div()
            .id(self.id_of("v3-sidebar"))
            .debug_selector({
                let sel = self.id_of("v3-sidebar");
                move || sel.to_string()
            })
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .min_h_0()
            .size_full()
            .can_drop(move |value, _, _| {
                value
                    .downcast_ref::<super::EntryDrag>()
                    .is_some_and(|drag| drag.timeline_clip.is_some() && drag.matches(&can_host))
            })
            .drag_over::<super::EntryDrag>(move |style, _, _, _| style.bg(wash))
            .on_drop(move |drag: &super::EntryDrag, _, cx| {
                let _ = tabs::detach_timeline_clip(&drop_host, drag, cx);
            })
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                if this.managing.is_some() && e.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.set_managing(false, window, cx);
                }
            }))
            .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, window, cx| {
                if this.managing.is_some() && !cx.has_active_drag() {
                    this.set_managing(false, window, cx);
                }
            }));
        if self.managing.is_some() {
            let row = self.managed_row(window, cx);
            // Not a cached view: a reused one leaves its rows out of the
            // accessibility tree.
            return content
                .child(row)
                .child(div().flex_1().min_h_0().child(self.structure.clone()))
                .into_any_element();
        }
        let selected = self
            .selected
            .as_ref()
            .and_then(|id| v.project.tabs.iter().find(|t| &t.id == id))
            .cloned();
        let controls = if self.filled && self.in_structure {
            self.template_structure
                .as_ref()
                .map(|view| view.update(cx, |view, cx| view.header(window, cx)))
        } else {
            selected
                .as_ref()
                // A phone has all its ways in the line below.
                .filter(|tab| self.filled && !self.phone && !tabs::is_gone(v, &tab.mount))
                .map(|tab| self.fill_layout_selector(tab.clone(), cx))
        };
        // The workspace tour's first step rings the row (M24).
        let row = self.tab_row(controls, window, cx);
        content = content.child(crate::pages::anchor(
            crate::pages::anchors::LEFT_PANEL_TAB,
            row,
            cx,
        ));
        let body = if self.filled && self.in_structure {
            self.template_structure.as_ref().map_or_else(
                || div().into_any_element(),
                |view| view.clone().into_any_element(),
            )
        } else if self.browsing_templates {
            self.template_list_body(window, cx)
        } else {
            selected.as_ref().map_or_else(
                || div().into_any_element(),
                |tab| self.body(tab, window, cx),
            )
        };
        // Per-tab count summary, unread Activity dot, and Collapse-All / Expand-All
        // utility strip when browsing entries in the regular sidebar, and in a
        // phone's however wide it stands.
        let strip = self.phone || !self.filled;
        let utility_strip = (strip && !self.in_structure && !self.browsing_templates)
            .then(|| {
                let tab = selected.as_ref()?;
                let v = self.host.book.v3()?;
                if tabs::is_gone(v, &tab.mount) {
                    return None;
                }
                let entries = match &tab.mount {
                    TabMount::Root => v.entries.len(),
                    TabMount::Entry { entry } => {
                        let mut seen = std::collections::HashSet::new();
                        let mut stack = vec![entry.as_str()];
                        while let Some(cur) = stack.pop() {
                            if let Some(level) = v.levels.get(cur) {
                                for c in &level.children {
                                    if seen.insert(c.as_str()) {
                                        stack.push(c.as_str());
                                    }
                                }
                                for m in &level.members {
                                    seen.insert(m.as_str());
                                }
                            }
                        }
                        seen.len()
                    }
                    TabMount::Book => v.book_entries().len(),
                    TabMount::View { .. } => 0,
                };
                let badges = super::unread_badges(&self.host.library, cx);
                let has_unread = super::tab_has_unread(v, &tab.mount, &badges);
                let fills = self.shows_fill();
                let toggle_all = self.displays.get(&tab.id).and_then(|(_, part, _)| {
                    let toggle = part.toggle_collapse_all.clone()?;
                    let state = part
                        .collapse_all_state
                        .as_ref()
                        .map(|read| read(cx))
                        .unwrap_or(super::CollapseAllState {
                            has_foldable: true,
                            any_expanded: false,
                        });
                    Some((toggle, state))
                });
                // The board and the islands fold nothing: the button keeps
                // its place, or the ways beside it would move.
                let toggle_all = if fills {
                    let nothing = super::CollapseAllState {
                        has_foldable: false,
                        any_expanded: false,
                    };
                    Some((
                        Rc::new(|_: &mut App| {}) as super::ToggleCollapseAll,
                        nothing,
                    ))
                } else {
                    toggle_all
                };
                let p = Theme::of(window, cx).palette;
                let s = Theme::of(window, cx).scale;
                let room = Theme::of(window, cx).density.column();
                let count = div()
                    .min_w_0()
                    .font_role(Role::Index)
                    .tabular_nums()
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.ink(4).solid());
                let words = tf(cx, keys::v3_shell::ENTRY_COUNT, &[("count", &entries)]);
                let count = if self.phone {
                    // Whole, or not at all where the ways need its room: cut
                    // short it says nothing. It wraps under its one line.
                    let mut count = count
                        .h(px(s.line_caption))
                        .overflow_hidden()
                        .flex()
                        .flex_wrap()
                        .child(div().w(px(0.5)).h_full())
                        .child(div().flex_none().whitespace_nowrap().child(words));
                    count.style().flex_shrink = Some(1000.0);
                    count
                } else {
                    count.truncate().child(words)
                };
                let switch = self.unfilled_layout_selector(tab, window, cx);
                Some(
                    div()
                        .flex_shrink_0()
                        .px(px(12.0))
                        .pt(px(room.count_before))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(count)
                        .when(has_unread, |el| {
                            el.child(
                                div()
                                    .flex_none()
                                    .size(px(6.0))
                                    .rounded_full()
                                    .bg(p.accent.solid()),
                            )
                        })
                        .child(div().flex_1())
                        .children(switch)
                        .when_some(toggle_all, |el, (toggle, state)| {
                            let mut btn =
                                PanelIconButton::new(self.id_of("v3-collapse-all"), Icon::ViewList)
                                    .label(t(
                                        cx,
                                        if state.any_expanded {
                                            keys::v5_files::COLLAPSE_ALL
                                        } else {
                                            keys::v5_files::EXPAND_ALL
                                        },
                                    ))
                                    .disabled(!state.has_foldable)
                                    .on_click(move |_, _, cx| toggle(cx));
                            if state.any_expanded {
                                btn = btn.accent();
                            }
                            let sel = self.id_of("v3-collapse-all");
                            el.child(
                                div()
                                    .debug_selector(move || sel.to_string())
                                    .flex_none()
                                    .child(btn),
                            )
                        })
                        .when(Theme::of(window, cx).touch(), |el| {
                            el.relative().child(dr_ui::touch::fixed())
                        })
                        .into_any_element(),
                )
            })
            .flatten();
        if let Some(strip) = utility_strip {
            content = content.child(strip);
        }
        // The keyboard asked for (⌘⇧L, ↓ on the Tab row, a click on a Tab
        // from the tree): the Tab's tree is made by now.
        let want_keys = std::mem::take(&mut self.want_tree_keys);
        let quiet_keys = std::mem::take(&mut self.want_tree_keys_quiet);
        if want_keys && !self.filled && !self.in_structure {
            self.land_keyboard(quiet_keys, window, cx);
        }
        let keyed = !self.filled && !self.shows_fill() && !self.in_structure;
        // 界面紧凑度 (r1206): the tree's padding, while it is a tree.
        let room = if self.shows_fill() {
            dr_ui::tokens::ColumnSpace::STANDARD
        } else {
            Theme::of(window, cx).density.column()
        };
        // On a phone the islands' canvas goes to the screen's edges.
        let to_the_edges = Theme::of(window, cx).touch()
            && self
                .selected
                .as_deref()
                .is_some_and(|tab| self.shows_canvas(tab, FillLayout::Island));
        content
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .when(!to_the_edges, |el| el.px(px(room.tree_pad_x)))
                    .py(px(room.tree_pad_y))
                    // A press round the tree that nothing in it took: the
                    // tree's blank space too, the keyboard landing in it.
                    .when(keyed, |el| {
                        el.on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _: &MouseDownEvent, window, cx| {
                                let walks = this
                                    .selected
                                    .as_ref()
                                    .and_then(|id| this.displays.get(id))
                                    .is_some_and(|(_, part, _)| part.land.is_some());
                                if window.default_prevented() || this.managing.is_some() || !walks {
                                    return;
                                }
                                this.want_tree_keys = true;
                                this.want_tree_keys_quiet = true;
                                window.prevent_default();
                                cx.notify();
                            }),
                        )
                    })
                    .child(body),
            )
            .when(super::custom_templates_enabled(cx), |el| {
                el.child(self.templates(window, cx))
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::Sidebar;
    use gpui::{Bounds, point, px, size};

    fn rect(x: f32, y: f32, w: f32) -> Option<Bounds<gpui::Pixels>> {
        Some(Bounds::new(point(px(x), px(y)), size(px(w), px(26.0))))
    }

    #[test]
    fn a_drop_lands_before_the_first_tab_it_is_above_or_left_of_the_middle_of() {
        // Two lines: three Tabs, then one.
        let rects = [
            rect(0.0, 0.0, 40.0),
            rect(44.0, 0.0, 40.0),
            rect(88.0, 0.0, 40.0),
            rect(0.0, 36.0, 40.0),
        ];
        let at = |x: f32, y: f32| Sidebar::index_at(&rects, point(px(x), px(y)));
        assert_eq!(at(5.0, 10.0), 0);
        assert_eq!(at(30.0, 10.0), 1);
        assert_eq!(
            at(120.0, 10.0),
            3,
            "past the first line's end: before the next line"
        );
        assert_eq!(at(5.0, 45.0), 3);
        assert_eq!(at(30.0, 45.0), 4, "the end");
    }

    #[test]
    fn a_tab_in_the_hand_over_its_own_place_or_off_the_row_is_home() {
        let rects = [
            rect(0.0, 0.0, 40.0),
            rect(44.0, 0.0, 40.0),
            rect(88.0, 0.0, 40.0),
        ];
        let lands = |from: Option<usize>, x: f32, inside: bool| {
            Sidebar::landing_at(&rects, from, point(px(x), px(10.0)), inside)
        };
        // The second Tab in the hand: either half of its own place, or the
        // first half of the next, is home.
        assert_eq!(lands(Some(1), 50.0, true), Some(1));
        assert_eq!(lands(Some(1), 80.0, true), Some(1));
        assert_eq!(lands(Some(1), 95.0, true), Some(1));
        // The next Tab's second half: after it.
        assert_eq!(lands(Some(1), 120.0, true), Some(3));
        assert_eq!(lands(Some(1), 5.0, true), Some(0));
        // Off the row: home.
        assert_eq!(lands(Some(1), 120.0, false), Some(1));
        // A row of the structure: lands where the hand is, off the row
        // nowhere.
        assert_eq!(lands(None, 95.0, true), Some(2));
        assert_eq!(lands(None, 95.0, false), None);
    }
}
