//! What is open: one navigation model.
//!
//! The 0.1 client kept "what is open" three times (the URL, the tab tree and
//! the selection) and synchronised them in both directions
//! (`useSyncSplitFocusedUrl.ts`, 322 lines). Here there is one [`Navigator`]:
//! the tab tree plus its own history. The page on the paper, the highlighted
//! cell in a sidebar and what Back and Forward go to are all read from it.
//!
//! The rules for opening, previews and splits are the 0.1 client's
//! (`store/ui-store.ts`, `docs/editor/split-tab-preview.md`):
//!
//! - opening something already open activates it (either side of a split);
//! - a single click opens a **preview**: it replaces the existing preview tab
//!   in place, or is appended; a double click (or [`Navigator::promote`])
//!   keeps it;
//! - when the active tab is a split whose focused side is a preview, a new
//!   preview replaces that side; a kept side leaves the split alone;
//! - splits never nest; the whole book always opens at the top level;
//! - closing the active tab activates its right neighbour, else the last.
//!
//! No tab active means the Project Home is showing, or the 「新建」 page
//! the dock's `+` and ⌘N open (r1204, the author's prototype 甲): a page of
//! its own, like the home page, that takes no pill.

pub mod location;

use std::collections::VecDeque;

use dr_model::id::{
    CustomModuleId, EntryId, EntryTemplateId, MediaItemId, ModuleId, TimelineViewId,
};
use serde::{Deserialize, Serialize};

/// Something a tab can show.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "kebab-case")]
pub enum Target {
    Entry {
        id: EntryId,
        module: Option<ModuleId>,
    },
    Template(EntryTemplateId),
    Material(MediaItemId),
    /// 整书视图: a level entry and everything under it in one scroll.
    Book(EntryId),
    /// 整书视图: an entire timeline view along its scale (`FlattenFrom::View`).
    BookView(TimelineViewId),
    /// 整书视图: one swimlane in a timeline view along its scale (`FlattenFrom::Lane`).
    BookLane {
        view: TimelineViewId,
        entry: EntryId,
    },
    /// The module workbench (`custom-modules.md` §8, CM3): one of my
    /// modules, worked on in a pill of the project in front; while it is in
    /// front the side columns hold what the workbench brings
    /// ([`crate::pages::add_page_panels`]).
    Module(CustomModuleId),
}

impl Target {
    /// The target a [`Target::key`] names.
    pub fn from_key(key: &str) -> Option<Target> {
        let (kind, id) = key.split_once(':')?;
        Some(match kind {
            "entry" => {
                let (id, module) = match id.split_once('/') {
                    Some((id, module)) => (id, Some(module.parse().ok()?)),
                    None => (id, None),
                };
                Target::Entry {
                    id: id.parse().ok()?,
                    module,
                }
            }
            "template" => Target::Template(id.parse().ok()?),

            "material" => Target::Material(id.parse().ok()?),
            "book" => Target::Book(id.parse().ok()?),
            "book-view" => Target::BookView(id.parse().ok()?),
            "module" => Target::Module(id.parse().ok()?),
            "book-lane" => {
                let (view, entry) = id.split_once('/')?;
                Target::BookLane {
                    view: view.parse().ok()?,
                    entry: entry.parse().ok()?,
                }
            }
            _ => return None,
        })
    }

    /// A stable key, unique among a book's targets.
    pub fn key(&self) -> String {
        match self {
            Target::Entry { id, module } => match module {
                Some(module) => format!("entry:{id}/{module}"),
                None => format!("entry:{id}"),
            },
            Target::Template(id) => format!("template:{id}"),

            Target::Material(id) => format!("material:{id}"),
            Target::Book(id) => format!("book:{id}"),
            Target::BookView(view) => format!("book-view:{view}"),
            Target::BookLane { view, entry } => format!("book-lane:{view}/{entry}"),
            Target::Module(id) => format!("module:{id}"),
        }
    }

    /// Whether this target opens a flattened book view (`BookEditor`).
    pub fn is_book(&self) -> bool {
        matches!(
            self,
            Target::Book(_) | Target::BookView(_) | Target::BookLane { .. }
        )
    }

    /// Where this target's whole-book view starts ([`dr_model::v3::FlattenFrom`]),
    /// when it is one.
    pub fn flatten_from(&self) -> Option<dr_model::v3::FlattenFrom> {
        match self {
            Target::Book(entry) => Some(dr_model::v3::FlattenFrom::Entry {
                entry: entry.clone(),
            }),
            Target::BookView(view) => Some(dr_model::v3::FlattenFrom::View { view: view.clone() }),
            Target::BookLane { view, entry } => Some(dr_model::v3::FlattenFrom::Lane {
                view: view.clone(),
                entry: entry.clone(),
            }),
            _ => None,
        }
    }

    /// Key used to store and restore this book view's reading position.
    pub fn book_position_key(&self) -> Option<String> {
        self.flatten_from()
            .map(|r| dr_editor::book::flatten_position_key(&r))
    }

    pub fn is_singleton(&self) -> bool {
        self.is_book()
    }

    /// Whether `self` and `other` are one page: an entry is one page
    /// whichever of its modules a target names (the module only says where
    /// to scroll), anything else only itself.
    pub fn same_page(&self, other: &Target) -> bool {
        match (self, other) {
            (Target::Entry { id: a, .. }, Target::Entry { id: b, .. }) => a == b,
            _ => self == other,
        }
    }

    /// The module a target names, if it names one.
    pub fn module(&self) -> Option<&ModuleId> {
        match self {
            Target::Entry { module, .. } => module.as_ref(),
            _ => None,
        }
    }
}

/// One side of a split, or a whole tab.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Leaf {
    pub target: Target,
    /// A preview is replaced by the next single-click open.
    pub preview: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Side {
    Left,
    Right,
}

impl Side {
    pub fn other(self) -> Side {
        match self {
            Side::Left => Side::Right,
            Side::Right => Side::Left,
        }
    }
}

/// Two leaves side by side in one tab.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Split {
    pub id: u64,
    pub left: Leaf,
    pub right: Leaf,
    pub focused: Side,
    /// The left pane's share of the width, 0.2–0.8.
    #[serde(deserialize_with = "crate::panes::lenient_ratio")]
    pub ratio: f32,
}

impl Split {
    pub fn side(&self, side: Side) -> &Leaf {
        match side {
            Side::Left => &self.left,
            Side::Right => &self.right,
        }
    }

    fn side_mut(&mut self, side: Side) -> &mut Leaf {
        match side {
            Side::Left => &mut self.left,
            Side::Right => &mut self.right,
        }
    }

    pub fn side_of(&self, target: &Target) -> Option<Side> {
        if self.left.target.same_page(target) {
            Some(Side::Left)
        } else if self.right.target.same_page(target) {
            Some(Side::Right)
        } else {
            None
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tab", rename_all = "kebab-case")]
pub enum Tab {
    Leaf(Leaf),
    Split(Split),
}

impl Tab {
    /// Unique among the open tabs: a leaf's target key, `split:<id>`.
    pub fn key(&self) -> String {
        match self {
            Tab::Leaf(leaf) => leaf.target.key(),
            Tab::Split(split) => format!("split:{}", split.id),
        }
    }

    /// The leaf whose page has the focus.
    pub fn focused(&self) -> &Leaf {
        match self {
            Tab::Leaf(leaf) => leaf,
            Tab::Split(split) => split.side(split.focused),
        }
    }

    /// Its one leaf, or a split's two (left first).
    pub fn leaves(&self) -> impl Iterator<Item = &Leaf> {
        let (a, b) = match self {
            Tab::Leaf(leaf) => (leaf, None),
            Tab::Split(split) => (&split.left, Some(&split.right)),
        };
        std::iter::once(a).chain(b)
    }

    pub fn contains(&self, target: &Target) -> bool {
        match self {
            Tab::Leaf(leaf) => leaf.target.same_page(target),
            Tab::Split(split) => split.side_of(target).is_some(),
        }
    }

    fn is_preview_leaf(&self) -> bool {
        matches!(self, Tab::Leaf(leaf) if leaf.preview)
    }
}

/// How [`Navigator::open`] opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Open {
    pub preview: bool,
    pub activate: bool,
    /// The page's title takes the caret, not its text (an entry just made
    /// from a create row: its head focuses the title once drawn, so the
    /// shell does not hand the editor the keyboard).
    pub title: bool,
    /// The keyboard stays where it is: the shell does not hand the page's
    /// editor the keyboard when it comes to the front (a preview from the
    /// left column's tree, KB).
    pub stay: bool,
}

impl Open {
    /// A single click: a preview, brought to the front.
    pub const PREVIEW: Open = Open {
        preview: true,
        activate: true,
        title: false,
        stay: false,
    };
    /// A double click, a new entity, a link: kept.
    pub const KEEP: Open = Open {
        preview: false,
        activate: true,
        title: false,
        stay: false,
    };

    /// The same, the page's title taking the caret.
    pub const fn at_title(self) -> Open {
        Open {
            title: true,
            ..self
        }
    }

    /// The same, the keyboard staying where it is (in the left column's
    /// tree): the page comes to the front without it.
    pub const fn stay(self) -> Open {
        Open { stay: true, ..self }
    }
}

/// A place in the history: the home page, the 「新建」 page, or a target.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Page {
    Home,
    /// The 「新建」 page (the dock's `+`, ⌘N): no tab active, like the home
    /// page.
    New,
    Target(Target),
}

/// Line numbers of the canonical Markdown view a location link names
/// (`#L12-L18`), handed to the editor to scroll to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lines {
    pub start: u32,
    pub end: Option<u32>,
}

/// The longest history kept.
pub const HISTORY_LIMIT: usize = 100;

/// The tab tree, which tab is active, and the history of pages.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "Kept")]
pub struct Navigator {
    tabs: Vec<Tab>,
    /// Index into `tabs`; `None` shows the Project Home, or the 「新建」
    /// page while `creating`.
    active: Option<usize>,
    next_split_id: u64,
    /// The 「新建」 page is showing (with no tab active). Not kept with the
    /// layout: a book opens on its home page, never on this one.
    #[serde(skip)]
    creating: bool,
    /// How many times the 「新建」 page was opened: what it was set to on
    /// one visit (where the new entry will live) is not kept for the next.
    #[serde(skip)]
    visits: u64,
    #[serde(skip)]
    history: VecDeque<Page>,
    #[serde(skip)]
    cursor: usize,
    /// Lines a location link asked for, for the page being opened.
    #[serde(skip)]
    reveal: Option<(Target, Lines)>,
    /// The module an open asked for on an entry page that was already
    /// open (under another of its targets): the page scrolls to it once.
    #[serde(skip)]
    section: Option<(Target, ModuleId)>,
}

/// What of a [`Navigator`] is kept with the layout, as it is read back: a
/// tab that does not read (another build's kind of page) is dropped alone.
#[derive(Deserialize)]
struct Kept {
    #[serde(default, deserialize_with = "crate::panes::lenient")]
    tabs: Vec<serde_json::Value>,
    #[serde(default, deserialize_with = "crate::panes::lenient")]
    active: Option<usize>,
    #[serde(default, deserialize_with = "crate::panes::lenient")]
    next_split_id: u64,
}

impl From<Kept> for Navigator {
    fn from(kept: Kept) -> Navigator {
        let read = |tab: &serde_json::Value| {
            let whole = serde_json::from_value(tab.clone()).ok();
            // Of a split with one page that does not read, the other.
            whole.or_else(|| {
                ["left", "right"].iter().find_map(|side| {
                    let leaf = serde_json::from_value(tab.get(side)?.clone()).ok()?;
                    Some(Tab::Leaf(leaf))
                })
            })
        };
        let tabs: Vec<Option<Tab>> = kept.tabs.iter().map(read).collect();
        let active = kept.active.map(|at| tabs.iter().take(at).flatten().count());
        Navigator {
            tabs: tabs.into_iter().flatten().collect(),
            active,
            next_split_id: kept.next_split_id.max(1),
            ..Navigator::default()
        }
    }
}

impl Default for Navigator {
    fn default() -> Self {
        Navigator {
            tabs: Vec::new(),
            active: None,
            next_split_id: 1,
            creating: false,
            visits: 0,
            history: VecDeque::from([Page::Home]),
            cursor: 0,
            reveal: None,
            section: None,
        }
    }
}

impl Navigator {
    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    pub fn active_index(&self) -> Option<usize> {
        self.active
    }

    pub fn active_tab(&self) -> Option<&Tab> {
        self.active.and_then(|i| self.tabs.get(i))
    }

    /// The page on the paper.
    pub fn page(&self) -> Page {
        match self.current() {
            Some(target) => Page::Target(target.clone()),
            None if self.creating => Page::New,
            None => Page::Home,
        }
    }

    /// Whether the 「新建」 page is showing.
    pub fn creating(&self) -> bool {
        self.active.is_none() && self.creating
    }

    /// Which opening of the 「新建」 page this is (it counts up each time
    /// the page is opened).
    pub fn visit(&self) -> u64 {
        self.visits
    }

    /// The target with the focus, if any (the focused side of a split).
    pub fn current(&self) -> Option<&Target> {
        self.active_tab().map(|tab| &tab.focused().target)
    }

    /// Whether a sidebar cell for `target` is drawn selected. A split's
    /// unfocused side is not: only the page with the focus is "where the
    /// author is".
    pub fn is_selected(&self, target: &Target) -> bool {
        self.current()
            .is_some_and(|current| current.same_page(target))
    }

    pub fn is_open(&self, target: &Target) -> bool {
        self.tabs.iter().any(|tab| tab.contains(target))
    }

    /// Opens `target` as `how` says. Returns whether anything changed.
    pub fn open(&mut self, target: Target, how: Open) -> bool {
        let before = (self.tabs.clone(), self.active);
        self.open_inner(target, how);
        let changed = (self.tabs.clone(), self.active) != before;
        self.record();
        changed
    }

    /// Opens `target` (kept) and remembers `lines` for its editor.
    pub fn open_at(&mut self, target: Target, lines: Option<Lines>) {
        self.reveal = lines.map(|lines| (target.clone(), lines));
        self.open(target, Open::KEEP);
    }

    /// The lines a link asked for, once, for `target`'s editor.
    pub fn take_reveal(&mut self, target: &Target) -> Option<Lines> {
        match &self.reveal {
            Some((t, _)) if t.same_page(target) => self.reveal.take().map(|(_, lines)| lines),
            _ => None,
        }
    }

    /// The module an open asked for on `target`'s page, once: the page was
    /// already open under another of its targets, and scrolls to it.
    pub fn take_section(&mut self, target: &Target) -> Option<ModuleId> {
        match &self.section {
            Some((t, _)) if t.same_page(target) => self.section.take().map(|(_, m)| m),
            _ => None,
        }
    }

    fn open_inner(&mut self, target: Target, how: Open) {
        // Something already open is activated, including either side of a
        // split that is not active.
        if let Some(index) = self.tabs.iter().position(|tab| tab.contains(&target)) {
            if !how.activate {
                return;
            }
            // One page per entry: a module named on an entry already open
            // under another target is where its page scrolls to.
            if let Some(module) = target.module()
                && !self.tabs[index].leaves().any(|leaf| leaf.target == target)
            {
                self.section = Some((target.clone(), module.clone()));
            }
            if let Tab::Split(split) = &mut self.tabs[index]
                && let Some(side) = split.side_of(&target)
            {
                split.focused = side;
            }
            if !how.preview
                && let Some(leaf) = self.leaf_mut(index, &target)
            {
                leaf.preview = false;
            }
            self.active = Some(index);
            return;
        }
        let leaf = Leaf {
            target: target.clone(),
            preview: how.preview,
        };
        // A preview replaces the focused side of the active split, if that
        // side is a preview. The whole book always opens at the top level.
        if how.activate
            && how.preview
            && !target.is_singleton()
            && let Some(index) = self.active
            && let Tab::Split(split) = &mut self.tabs[index]
            && split.side(split.focused).preview
        {
            let focused = split.focused;
            *split.side_mut(focused) = leaf;
            return;
        }
        let index = if how.preview {
            match self.tabs.iter().position(Tab::is_preview_leaf) {
                Some(index) => {
                    self.tabs[index] = Tab::Leaf(leaf);
                    index
                }
                None => {
                    self.tabs.push(Tab::Leaf(leaf));
                    self.tabs.len() - 1
                }
            }
        } else {
            self.tabs.push(Tab::Leaf(leaf));
            self.tabs.len() - 1
        };
        if how.activate {
            self.active = Some(index);
        }
    }

    fn leaf_mut(&mut self, index: usize, target: &Target) -> Option<&mut Leaf> {
        match self.tabs.get_mut(index)? {
            Tab::Leaf(leaf) if leaf.target.same_page(target) => Some(leaf),
            Tab::Split(split) => {
                let side = split.side_of(target)?;
                Some(split.side_mut(side))
            }
            _ => None,
        }
    }

    /// Keeps a preview (a double click on its pill or its cell).
    pub fn promote(&mut self, target: &Target) -> bool {
        let Some(index) = self.tabs.iter().position(|tab| tab.contains(target)) else {
            return false;
        };
        match self.leaf_mut(index, target) {
            Some(leaf) if leaf.preview => {
                leaf.preview = false;
                true
            }
            _ => false,
        }
    }

    /// Activates the tab at `index`.
    pub fn activate(&mut self, index: usize) -> bool {
        if index >= self.tabs.len() || self.active == Some(index) {
            return false;
        }
        self.active = Some(index);
        self.record();
        true
    }

    /// Focuses one side of the split at `index`.
    pub fn focus_side(&mut self, index: usize, side: Side) -> bool {
        let Some(Tab::Split(split)) = self.tabs.get_mut(index) else {
            return false;
        };
        let changed = split.focused != side || self.active != Some(index);
        split.focused = side;
        self.active = Some(index);
        self.record();
        changed
    }

    /// The Project Home: no tab active.
    pub fn go_home(&mut self) -> bool {
        let changed = self.active.is_some() || self.creating;
        self.active = None;
        self.creating = false;
        self.record();
        changed
    }

    /// The 「新建」 page (the dock's `+`, ⌘N): no tab active, no pill of its
    /// own. Opened again while it shows, it changes nothing.
    pub fn go_new(&mut self) -> bool {
        if self.creating() {
            return false;
        }
        self.active = None;
        self.creating = true;
        self.visits += 1;
        self.record();
        true
    }

    /// Closes the tab at `index`. The active tab passes to its right
    /// neighbour, else to the new last tab; with none left, the home page.
    pub fn close(&mut self, index: usize) -> bool {
        if index >= self.tabs.len() {
            return false;
        }
        self.tabs.remove(index);
        self.active = match self.active {
            Some(active) if active == index => {
                if self.tabs.is_empty() {
                    None
                } else {
                    Some(index.min(self.tabs.len() - 1))
                }
            }
            Some(active) if active > index => Some(active - 1),
            other => other,
        };
        self.record();
        true
    }

    /// Closes the active tab (⌘W).
    pub fn close_active(&mut self) -> bool {
        match self.active {
            Some(index) => self.close(index),
            None => false,
        }
    }

    /// Closes one side of a split; the other side becomes the whole tab.
    pub fn close_side(&mut self, index: usize, side: Side) -> bool {
        let Some(Tab::Split(split)) = self.tabs.get(index) else {
            return false;
        };
        let keep = split.side(side.other()).clone();
        self.tabs[index] = Tab::Leaf(keep);
        self.record();
        true
    }

    /// Moves the tab at `from` so it lands at `to` (an index into the list
    /// without it), keeping the active tab active.
    pub fn reorder(&mut self, from: usize, to: usize) -> bool {
        if from >= self.tabs.len() {
            return false;
        }
        let to = to.min(self.tabs.len() - 1);
        if from == to {
            return false;
        }
        let active_key = self.active_tab().map(Tab::key);
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.active = active_key.and_then(|key| self.tabs.iter().position(|t| t.key() == key));
        true
    }

    /// A pill dragged onto one half of the paper: the active page and the
    /// dragged tab's page share the tab, the dragged one on `side`. A split
    /// active tab gets its `side` replaced. Returns whether a split happened.
    pub fn split_with(&mut self, dragged: usize, side: Side) -> bool {
        let Some(active) = self.active else {
            return false;
        };
        if dragged == active || dragged >= self.tabs.len() {
            return false;
        }
        let incoming = match &self.tabs[dragged] {
            Tab::Leaf(leaf) => leaf.clone(),
            Tab::Split(split) => split.side(split.focused).clone(),
        };
        if incoming.target.is_singleton() && matches!(self.tabs[active], Tab::Split(_)) {
            return false;
        }
        let id = self.next_split_id;
        let replaced = match &self.tabs[active] {
            Tab::Leaf(leaf) => {
                let (left, right) = match side {
                    Side::Left => (incoming, leaf.clone()),
                    Side::Right => (leaf.clone(), incoming),
                };
                self.next_split_id += 1;
                Tab::Split(Split {
                    id,
                    left,
                    right,
                    focused: side,
                    ratio: 0.5,
                })
            }
            Tab::Split(split) => {
                let mut split = split.clone();
                *split.side_mut(side) = incoming;
                split.focused = side;
                Tab::Split(split)
            }
        };
        self.tabs[active] = replaced;
        self.tabs.remove(dragged);
        self.active = Some(if dragged < active { active - 1 } else { active });
        self.record();
        true
    }

    /// A split without the mouse: the page in front keeps the left half and
    /// the tab beside it (the next one, else the one before) takes the right
    /// one. On a split, the half in front closes, as with its seam's button.
    pub fn toggle_split(&mut self) -> bool {
        let Some(active) = self.active else {
            return false;
        };
        let focused = match self.tabs.get(active) {
            Some(Tab::Split(split)) => Some(split.focused),
            _ => None,
        };
        if let Some(side) = focused {
            return self.close_side(active, side);
        }
        let beside = match active + 1 {
            next if next < self.tabs.len() => Some(next),
            _ => active.checked_sub(1),
        };
        beside.is_some_and(|tab| self.split_with(tab, Side::Right))
    }

    /// The half of the split in front that is not focused.
    pub fn focus_other_side(&mut self) -> bool {
        let Some(active) = self.active else {
            return false;
        };
        match self.tabs.get(active) {
            Some(Tab::Split(split)) => {
                let side = split.focused.other();
                self.focus_side(active, side)
            }
            _ => false,
        }
    }

    /// Sets a split's width share.
    pub fn set_ratio(&mut self, index: usize, ratio: f32) {
        if let Some(Tab::Split(split)) = self.tabs.get_mut(index) {
            split.ratio = ratio.clamp(0.2, 0.8);
        }
    }

    /// Swaps the left and right sides of a split tab, keeping focus on the same page.
    pub fn swap_split(&mut self, index: usize) -> bool {
        let Some(Tab::Split(split)) = self.tabs.get_mut(index) else {
            return false;
        };
        std::mem::swap(&mut split.left, &mut split.right);
        split.focused = split.focused.other();
        self.record();
        true
    }

    /// A target was deleted (or trashed): its tabs close and it leaves the
    /// history. The 0.1 client's `closeTabsForEntity`.
    pub fn forget(&mut self, target: &Target) {
        let mut index = 0;
        while index < self.tabs.len() {
            match &self.tabs[index] {
                Tab::Leaf(leaf) if leaf.target.same_page(target) => {
                    self.close(index);
                    continue;
                }
                Tab::Split(split) => {
                    if let Some(side) = split.side_of(target) {
                        self.close_side(index, side);
                    }
                }
                _ => {}
            }
            index += 1;
        }
        let before = self.cursor;
        let mut kept = VecDeque::new();
        let mut cursor = 0;
        for (i, page) in self.history.drain(..).enumerate() {
            if matches!(&page, Page::Target(t) if t.same_page(target)) {
                continue;
            }
            if kept.back() == Some(&page) {
                continue;
            }
            if i <= before {
                cursor = kept.len();
            }
            kept.push_back(page);
        }
        if kept.is_empty() {
            kept.push_back(Page::Home);
        }
        self.history = kept;
        self.cursor = cursor.min(self.history.len() - 1);
        self.record();
    }

    // History.

    /// Notes the current page, unless it already is the one under the
    /// cursor. Anything forward of the cursor is dropped.
    fn record(&mut self) {
        // A tab came to the front: the 「新建」 page is left. Closing the
        // last tab later shows the home page, not this one.
        if self.active.is_some() {
            self.creating = false;
        }
        let page = self.page();
        if self.history.get(self.cursor) == Some(&page) {
            return;
        }
        self.history.truncate(self.cursor + 1);
        self.history.push_back(page);
        while self.history.len() > HISTORY_LIMIT {
            self.history.pop_front();
        }
        self.cursor = self.history.len() - 1;
    }

    pub fn can_go_back(&self) -> bool {
        self.cursor > 0
    }

    pub fn can_go_forward(&self) -> bool {
        self.cursor + 1 < self.history.len()
    }

    /// Back (⌘[): the previous page, opened again as a preview if its tab
    /// was closed.
    pub fn back(&mut self) -> bool {
        if !self.can_go_back() {
            return false;
        }
        self.cursor -= 1;
        self.show_history_page();
        true
    }

    /// Forward (⌘]).
    pub fn forward(&mut self) -> bool {
        if !self.can_go_forward() {
            return false;
        }
        self.cursor += 1;
        self.show_history_page();
        true
    }

    fn show_history_page(&mut self) {
        match self.history[self.cursor].clone() {
            Page::Home => {
                self.active = None;
                self.creating = false;
            }
            Page::New => {
                self.active = None;
                self.creating = true;
                self.visits += 1;
            }
            Page::Target(target) => {
                self.open_inner(target, Open::PREVIEW);
                if self.active.is_some() {
                    self.creating = false;
                }
            }
        }
    }

    pub fn history(&self) -> impl Iterator<Item = &Page> {
        self.history.iter()
    }

    /// Restores a saved tab tree (the per-book layout); targets `exists`
    /// rejects are dropped, and so is a page a tab before already shows (a
    /// page is open once). The history starts at the restored page.
    pub fn restored(mut saved: Navigator, exists: impl Fn(&Target) -> bool) -> Navigator {
        let mut tabs: Vec<Tab> = Vec::new();
        let mut active = None;
        for (at, tab) in std::mem::take(&mut saved.tabs).into_iter().enumerate() {
            let open = |target: &Target| tabs.iter().position(|tab| tab.contains(target));
            if saved.active == Some(at) {
                active = Some(open(&tab.focused().target).unwrap_or(tabs.len()));
            }
            let keep = |leaf: &Leaf| exists(&leaf.target) && open(&leaf.target).is_none();
            let tab = match tab {
                Tab::Leaf(leaf) => keep(&leaf).then_some(Tab::Leaf(leaf)),
                Tab::Split(mut split) => {
                    split.ratio = split.ratio.clamp(0.2, 0.8);
                    let twice = split.left.target.same_page(&split.right.target);
                    match (keep(&split.left), keep(&split.right) && !twice) {
                        (true, true) => Some(Tab::Split(split)),
                        (true, false) => Some(Tab::Leaf(split.left)),
                        (false, true) => Some(Tab::Leaf(split.right)),
                        (false, false) => None,
                    }
                }
            };
            tabs.extend(tab);
        }
        saved.active = saved.active.and_then(|_| {
            let last = tabs.len().checked_sub(1)?;
            Some(active.unwrap_or(last).min(last))
        });
        saved.tabs = tabs;
        let max_split = saved
            .tabs
            .iter()
            .filter_map(|t| match t {
                Tab::Split(s) => Some(s.id),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        saved.next_split_id = saved.next_split_id.max(max_split + 1);
        saved.creating = false;
        saved.history = VecDeque::from([saved.page()]);
        saved.cursor = 0;
        saved.reveal = None;
        saved.section = None;
        saved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(n: u32) -> Target {
        Target::Entry {
            id: dr_model::id::EntryId::parse(&format!("c{n}")).unwrap(),
            module: Some("mod-prose".parse().unwrap()),
        }
    }

    fn el(n: u32) -> Target {
        Target::Entry {
            id: dr_model::id::EntryId::parse(&format!("e{n}")).unwrap(),
            module: None,
        }
    }

    fn keys(nav: &Navigator) -> Vec<String> {
        nav.tabs()
            .iter()
            .map(|tab| match tab {
                Tab::Leaf(leaf) if leaf.preview => format!("~{}", leaf.target.key()),
                tab => tab.key(),
            })
            .collect()
    }

    #[test]
    fn a_single_click_replaces_the_preview_and_a_double_click_keeps_it() {
        let mut nav = Navigator::default();
        nav.open(ch(1), Open::PREVIEW);
        nav.open(ch(2), Open::PREVIEW);
        assert_eq!(keys(&nav), ["~entry:c2/mod-prose"]);
        assert!(nav.promote(&ch(2)));
        nav.open(ch(3), Open::PREVIEW);
        assert_eq!(keys(&nav), ["entry:c2/mod-prose", "~entry:c3/mod-prose"]);
        nav.open(el(1), Open::KEEP);
        assert_eq!(
            keys(&nav),
            ["entry:c2/mod-prose", "~entry:c3/mod-prose", "entry:e1"]
        );
        // Something open is activated, not reopened.
        nav.open(ch(2), Open::PREVIEW);
        assert_eq!(nav.current(), Some(&ch(2)));
        assert_eq!(nav.tabs().len(), 3);
        // Opening a preview tab "kept" keeps it.
        nav.open(ch(3), Open::KEEP);
        assert_eq!(
            keys(&nav),
            ["entry:c2/mod-prose", "entry:c3/mod-prose", "entry:e1"]
        );
    }

    #[test]
    fn selection_follows_the_focused_side_only() {
        let mut nav = Navigator::default();
        nav.open(ch(1), Open::KEEP);
        nav.open(ch(2), Open::KEEP);
        // Drag tab 1 (c2) onto the right half while c1 is active.
        nav.activate(0);
        assert!(nav.split_with(1, Side::Right));
        assert_eq!(nav.tabs().len(), 1);
        assert!(nav.is_selected(&ch(2)));
        assert!(!nav.is_selected(&ch(1)));
        nav.focus_side(0, Side::Left);
        assert!(nav.is_selected(&ch(1)));
        assert!(nav.is_open(&ch(2)));
    }

    #[test]
    fn a_split_is_made_crossed_and_undone_without_a_mouse() {
        let mut nav = Navigator::default();
        // Nothing beside it, and Project Home, are no halves.
        nav.open(ch(1), Open::KEEP);
        assert!(!nav.toggle_split());
        assert!(!nav.focus_other_side());
        nav.open(ch(2), Open::KEEP);
        nav.open(ch(3), Open::KEEP);
        nav.go_home();
        assert!(!nav.toggle_split());
        // The next tab takes the right half.
        nav.activate(0);
        assert!(nav.toggle_split());
        assert_eq!(nav.tabs().len(), 2);
        assert_eq!(nav.current(), Some(&ch(2)));
        assert!(nav.focus_other_side());
        assert_eq!(nav.current(), Some(&ch(1)));
        // Undone, the half in front goes and the other is the page.
        assert!(nav.toggle_split());
        assert_eq!(nav.tabs().len(), 2);
        assert_eq!(nav.current(), Some(&ch(2)));
        // From the last tab, the one before it.
        nav.activate(1);
        assert!(nav.toggle_split());
        assert_eq!(nav.tabs().len(), 1);
        assert_eq!(nav.current(), Some(&ch(2)));
    }

    #[test]
    fn a_preview_replaces_only_the_focused_preview_side_of_a_split() {
        let mut nav = Navigator::default();
        nav.open(ch(1), Open::KEEP);
        nav.open(ch(2), Open::PREVIEW);
        nav.activate(0);
        nav.split_with(1, Side::Right);
        // The right side is a preview and focused: a preview replaces it.
        nav.open(ch(3), Open::PREVIEW);
        let Tab::Split(split) = &nav.tabs()[0] else {
            panic!("split")
        };
        assert_eq!(split.right.target, ch(3));
        // The kept left side is never replaced: the preview goes to the top level.
        nav.focus_side(0, Side::Left);
        nav.open(ch(4), Open::PREVIEW);
        assert_eq!(nav.tabs().len(), 2);
        assert_eq!(nav.current(), Some(&ch(4)));
        // A level's book view opens at the top level even from a preview side.
        nav.focus_side(0, Side::Right);
        nav.open(Target::Book("lvl-1".parse().unwrap()), Open::PREVIEW);
        assert!(matches!(&nav.tabs()[0], Tab::Split(s) if s.right.target == ch(3)));
        assert!(Target::from_key("book").is_none());
        assert!(Target::from_key("book:").is_none());
        assert_eq!(
            Target::from_key("book:lvl-1"),
            Some(Target::Book("lvl-1".parse().unwrap()))
        );
        let bv = Target::BookView("tv-1".parse().unwrap());
        assert_eq!(bv.key(), "book-view:tv-1");
        assert_eq!(Target::from_key("book-view:tv-1"), Some(bv.clone()));
        assert!(bv.is_singleton());
        assert_eq!(bv.book_position_key().as_deref(), Some("view:tv-1"));

        let bl = Target::BookLane {
            view: "tv-1".parse().unwrap(),
            entry: "lane-1".parse().unwrap(),
        };
        assert_eq!(bl.key(), "book-lane:tv-1/lane-1");
        assert_eq!(Target::from_key("book-lane:tv-1/lane-1"), Some(bl.clone()));
        assert!(Target::from_key("book-lane:tv-1").is_none());
        assert!(Target::from_key("book-lane:tv-1/").is_none());
        assert!(Target::from_key("book-lane:/lane-1").is_none());
        assert!(bl.is_singleton());
        assert_eq!(bl.book_position_key().as_deref(), Some("lane:tv-1/lane-1"));
        let json = serde_json::to_string(&bl).unwrap();
        assert_eq!(serde_json::from_str::<Target>(&json).unwrap(), bl);
    }

    #[test]
    fn closing_the_active_tab_activates_its_right_neighbour_then_home() {
        let mut nav = Navigator::default();
        for n in 1..=3 {
            nav.open(ch(n), Open::KEEP);
        }
        nav.activate(1);
        nav.close_active();
        assert_eq!(nav.current(), Some(&ch(3)));
        nav.close_active();
        assert_eq!(nav.current(), Some(&ch(1)));
        nav.close_active();
        assert_eq!(nav.page(), Page::Home);
        assert!(!nav.close_active());
    }

    /// r1204 (the author's prototype 甲): the dock's `+` opens the 「新建」
    /// page, a page of its own with no tab active; a tab coming to the
    /// front leaves it, and closing the last tab then shows the home page.
    #[test]
    fn the_new_page_is_a_page_without_a_tab() {
        let mut nav = Navigator::default();
        nav.open(ch(1), Open::KEEP);
        assert!(nav.go_new());
        assert_eq!(nav.page(), Page::New);
        assert!(nav.creating());
        assert_eq!(nav.current(), None);
        assert_eq!(nav.tabs().len(), 1, "no pill of its own");
        let first = nav.visit();
        assert!(!nav.go_new(), "already showing");
        assert_eq!(nav.visit(), first);
        // Back to the chapter and forward to the page again.
        assert!(nav.back());
        assert_eq!(nav.current(), Some(&ch(1)));
        assert!(!nav.creating());
        assert!(nav.forward());
        assert_eq!(nav.page(), Page::New);
        assert!(nav.visit() > first, "a visit of its own");
        // A tab to the front leaves it; closing the last tab is home.
        nav.activate(0);
        assert_eq!(nav.page(), Page::Target(ch(1)));
        nav.close_active();
        assert_eq!(nav.page(), Page::Home);
        // The home page leaves it too.
        nav.go_new();
        assert!(nav.go_home());
        assert_eq!(nav.page(), Page::Home);
        // Never restored with a layout.
        nav.go_new();
        let restored = Navigator::restored(nav.clone(), |_| true);
        assert_eq!(restored.page(), Page::Home);
    }

    #[test]
    fn back_and_forward_walk_the_pages_and_reopen_closed_ones() {
        let mut nav = Navigator::default();
        nav.open(ch(1), Open::KEEP);
        nav.open(ch(2), Open::KEEP);
        nav.go_home();
        assert!(nav.back());
        assert_eq!(nav.current(), Some(&ch(2)));
        assert!(nav.back());
        assert_eq!(nav.current(), Some(&ch(1)));
        assert!(nav.back());
        assert_eq!(nav.page(), Page::Home);
        assert!(!nav.back());
        assert!(nav.forward());
        assert_eq!(nav.current(), Some(&ch(1)));
        // Closed in the meantime: reopened as a preview.
        nav.close(1);
        assert!(nav.forward());
        assert_eq!(nav.current(), Some(&ch(2)));
        nav.back();
        assert_eq!(nav.current(), Some(&ch(1)));
        assert!(matches!(&nav.tabs()[1], Tab::Leaf(l) if l.preview));
        // Going somewhere new drops the forward pages.
        nav.open(el(1), Open::KEEP);
        assert!(!nav.can_go_forward());
    }

    #[test]
    fn the_history_is_bounded() {
        let mut nav = Navigator::default();
        for n in 0..(HISTORY_LIMIT as u32 + 20) {
            nav.open(ch(n), Open::PREVIEW);
        }
        assert_eq!(nav.history().count(), HISTORY_LIMIT);
    }

    #[test]
    fn reordering_keeps_the_active_tab() {
        let mut nav = Navigator::default();
        for n in 1..=4 {
            nav.open(ch(n), Open::KEEP);
        }
        nav.activate(1);
        assert!(nav.reorder(0, 3));
        assert_eq!(
            keys(&nav),
            [
                "entry:c2/mod-prose",
                "entry:c3/mod-prose",
                "entry:c4/mod-prose",
                "entry:c1/mod-prose"
            ]
        );
        assert_eq!(nav.current(), Some(&ch(2)));
    }

    #[test]
    fn a_deleted_target_closes_its_tabs_and_leaves_the_history() {
        let mut nav = Navigator::default();
        nav.open(ch(1), Open::KEEP);
        nav.open(ch(2), Open::KEEP);
        nav.open(ch(3), Open::KEEP);
        nav.activate(0);
        nav.split_with(2, Side::Right);
        nav.forget(&ch(3));
        assert_eq!(keys(&nav), ["entry:c1/mod-prose", "entry:c2/mod-prose"]);
        nav.forget(&ch(1));
        assert!(nav.history().all(|p| p != &Page::Target(ch(1))));
        nav.back();
        assert_ne!(nav.current(), Some(&ch(1)));
    }

    #[test]
    fn a_location_link_carries_its_lines_to_the_page_once() {
        let mut nav = Navigator::default();
        nav.open_at(
            ch(1),
            Some(Lines {
                start: 12,
                end: Some(18),
            }),
        );
        assert_eq!(nav.current(), Some(&ch(1)));
        assert_eq!(nav.take_reveal(&ch(2)), None);
        assert_eq!(
            nav.take_reveal(&ch(1)),
            Some(Lines {
                start: 12,
                end: Some(18)
            })
        );
        assert_eq!(nav.take_reveal(&ch(1)), None);
    }

    /// WIN-028: one thing in the kept layout that does not read took all of
    /// it, and what replaced it was written over it.
    #[test]
    fn what_does_not_read_in_a_kept_tree_is_dropped_alone() {
        let mut nav = Navigator::default();
        for n in 1..=5 {
            nav.open(ch(n), Open::KEEP);
        }
        assert!(nav.split_with(0, Side::Right));
        let kept = serde_json::to_value(&nav).unwrap();
        let read = |edit: &dyn Fn(&mut serde_json::Value)| {
            let mut kept = kept.clone();
            edit(&mut kept);
            let nav: Navigator = serde_json::from_value(kept).unwrap();
            Navigator::restored(nav, |_| true)
        };
        assert_eq!(read(&|_| ()).tabs(), nav.tabs());
        let current = nav.current().cloned();
        assert!(current.is_some());

        // A kind of page this build does not have, before the active tab.
        let one = read(&|kept| kept["tabs"][0]["target"]["kind"] = "chapter".into());
        assert_eq!(one.tabs(), &nav.tabs()[1..]);
        assert_eq!(one.current().cloned(), current);

        // A page kept twice is open once.
        let twice = read(&|kept| {
            let first = kept["tabs"][0].clone();
            kept["tabs"].as_array_mut().unwrap().insert(1, first);
        });
        assert_eq!(twice.tabs(), nav.tabs());

        // An active tab there is not is the last.
        let far = read(&|kept| kept["active"] = 99.into());
        assert_eq!(far.active_index(), Some(nav.tabs().len() - 1));

        // A share that leaves one half out of sight.
        for (kept_as, shown) in [(0.0, 0.2), (-1.0, 0.2), (5.0, 0.8)] {
            let split = read(&|kept| {
                for tab in kept["tabs"].as_array_mut().unwrap() {
                    if tab["tab"] == "split" {
                        tab["ratio"] = kept_as.into();
                    }
                }
            });
            let ratio = split.tabs().iter().find_map(|tab| match tab {
                Tab::Split(split) => Some(split.ratio),
                Tab::Leaf(_) => None,
            });
            assert_eq!(ratio, Some(shown));
        }
    }

    #[test]
    fn a_saved_tree_restores_without_targets_that_are_gone() {
        let mut nav = Navigator::default();
        nav.open(ch(1), Open::KEEP);
        nav.open(ch(2), Open::KEEP);
        nav.open(ch(3), Open::KEEP);
        nav.activate(0);
        nav.split_with(1, Side::Left);
        let json = serde_json::to_string(&nav).unwrap();
        let saved: Navigator = serde_json::from_str(&json).unwrap();
        let restored = Navigator::restored(saved, |t| t != &ch(2));
        assert_eq!(
            keys(&restored),
            ["entry:c1/mod-prose", "entry:c3/mod-prose"]
        );
        assert_eq!(restored.page(), Page::Target(ch(1)));
        assert!(!restored.can_go_back());
    }

    #[test]
    fn an_entry_opens_in_one_tab_whichever_module_a_target_names() {
        let page = |module: Option<&str>| Target::Entry {
            id: dr_model::id::EntryId::parse("c7").unwrap(),
            module: module.map(|m| m.parse().unwrap()),
        };
        let mut nav = Navigator::default();
        // From the left column (the entry) and from the home page (its
        // body): one tab, selected either way.
        nav.open(page(None), Open::KEEP);
        nav.open(page(Some("mod-prose")), Open::PREVIEW);
        assert_eq!(keys(&nav), ["entry:c7"]);
        assert!(nav.is_selected(&page(None)));
        assert!(nav.is_selected(&page(Some("mod-prose"))));
        // The module is where the open page scrolls to, once.
        assert_eq!(
            nav.take_section(&page(None)).map(|m| m.to_string()),
            Some("mod-prose".to_owned())
        );
        assert_eq!(nav.take_section(&page(None)), None);
        // The target the tab was opened with asks for no scroll.
        nav.open(page(None), Open::KEEP);
        assert_eq!(nav.take_section(&page(None)), None);
        // Another entry still has a tab of its own.
        nav.open(ch(1), Open::KEEP);
        assert_eq!(keys(&nav), ["entry:c7", "entry:c1/mod-prose"]);
        // Trashing the entry closes its tab whichever target names it.
        nav.forget(&page(Some("mod-other")));
        assert_eq!(keys(&nav), ["entry:c1/mod-prose"]);
        assert!(
            nav.history()
                .all(|p| !matches!(p, Page::Target(t) if t.same_page(&page(None))))
        );
    }
}
