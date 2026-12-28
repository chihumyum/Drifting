//! What the editor does around the author's typing (F4e, second batch):
//! the @ picker, the slash menu, automatic entity links and their repair,
//! and the selection bar. One [`Assist`] sits beside each editor view
//! ([`crate::ChapterEditor`], [`crate::BookEditor`]); the view puts its
//! overlay next to the editor and its key handlers around it ([`wrap`]).
//!
//! The 0.1 client's rules (`entity-mention-suggestion.ts`,
//! `slash-menu.ts`, `editor-selection-bar.ts`), and where they changed:
//!
//! - **@ picker.** `@` (or the full-width `＠`) opens it at a paragraph's
//!   start, after a space, or after any character that is not an ASCII
//!   letter or digit, so `他@` in a Chinese sentence opens it too (the 0.1
//!   client needed a space before it, a Tiptap default nobody chose) while
//!   `a@b.c` does not. The query runs to the caret and stops at whitespace.
//!   Rows: element names and aliases (each alias its own row), then chapter
//!   and idea titles, those containing the query (case-insensitive), at most
//!   30; then 「创建要素「名字」」 when no element is called that. ↑↓ move
//!   (and wrap), Enter or a click chooses, Esc closes and leaves the text;
//!   it stays closed until the trigger goes. Choosing replaces `@query` with
//!   the name linked to its target and a space, one undo step. Creating
//!   makes the element (in the book's first category) and links it.
//! - **Slash menu.** `/` (or `／`) anywhere; the query stops at whitespace.
//!   Every way to style text ([`Format`]: what a paragraph can be, then what
//!   words can be), what it can put in ([`Insert`]), then 条目链接, 待办,
//!   批注, 位置链接. A material note leaves out 待办 and 位置链接; a comment
//!   has the formats it can keep and 条目链接. Rows match by their name or by
//!   `h1`, `quote`, `rule` …. Choosing removes `/query` and does it, one undo
//!   step; a format of words is on for what is typed next. With no matching
//!   row nothing shows (the 0.1 client showed an empty menu).
//! - **Automatic links and repair**: [`crate::entity_links`].
//! - **Selection bar.** 180 ms after a selection with words in it settles
//!   (the mouse up), a bar floats 8 px above it (below when there is no
//!   room): what a paragraph can be, and under that what words can be with
//!   添加批注 at the end; the same formats as the slash menu. It stays, where
//!   it is, while formats are put on and taken off, and as long as the same
//!   words are selected. It hides on typing, on a new selection (and comes
//!   back when that settles), when the editor loses focus, and on Esc. Never
//!   on a right click: there are no custom
//!   context menus.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use dr_model::pos::{PosKey, cmp_pos};
use dr_store::asset::Variant;
use dr_text::autolink::LinkTarget;
use dr_ui::components::menu::{float_shadow, slab_edge};
use dr_ui::components::{
    Align, IconButton, Layer, Menu, MenuItem, MenuWidth, Place, RowIcon, menu::room_by, paper,
    scroll_y,
};
use dr_ui::fonts::{Role, weight};
use dr_ui::input::{FieldEvent, TextField};
use dr_ui::sand::{self, Icon};
use dr_ui::style::DrStyled as _;
use dr_ui::theme::Theme;
use dr_ui::tokens::{radius, surface};
use dr_workspace::commands::ListIn;
use dr_workspace::commands::asset::{
    AssetFolderInfo, AssetFolderList, AssetFolderListIn, AssetInfo, AssetList,
};
use dr_workspace::{Actor, Workspace};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, ElementId, Entity, EventEmitter,
    Focusable as _, InteractiveElement, IntoElement, KeyDownEvent, ObjectFit, ParentElement,
    PathPromptOptions, Pixels, Point, Render, SharedString, StatefulInteractiveElement, Styled,
    StyledImage as _, Subscription, Task, Window, canvas, div, img, point, px, size,
};
use gpui_prose::input::actions::{MoveDown, MoveUp, Newline};
use gpui_prose::render::DecorationEvent;
use gpui_prose::schema::{block, inline};
use gpui_prose::text::{BlockKind, ORIGIN_USER};
use gpui_prose::{EditorEvent, HostStep, ProseEditor};

use crate::entity_links::{self, NameIndex};
use crate::file_host::EditorFileStrings;

mod formats;
pub mod phone;
pub mod relate;

pub use formats::{Format, Insert};

/// The pause after typing before automatic links are written.
pub const LINK_DELAY: Duration = Duration::from_millis(500);
/// How long a selection rests before its bar shows.
pub const BAR_DELAY: Duration = Duration::from_millis(180);
const MAX_ROWS: usize = 30;
const MAX_QUERY: usize = 32;
const BAR_BUTTON: f32 = 30.;
const BAR_PAD: f32 = 4.;
const BAR_GAP: f32 = 8.;
/// How high the picker and the slash menu are at most: eleven rows and part
/// of the next, which says there is more.
const MENU_MOST: f32 = 384.;
const BAR_LINE: f32 = 4.5;
/// How far from its own place the bar may stay when a format moved the words.
const BAR_STAYS: f32 = 40.;

/// Which picker is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuKind {
    /// `@`: entity links.
    Mention,
    /// `/`: paragraph formats.
    Slash,
    /// 插入素材…: a note's images and PDFs (opened from the slash menu, not
    /// by a typed trigger; any edit or caret move closes it).
    Material,
}

/// Drifting's own entries of the slash menu, after the formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlashAction {
    /// 人物链接: the @ picker, here.
    Mention,
    /// 待办: a TODO marker at the paragraph's start (projected into TODOs).
    Todo,
    /// 批注: the host's comment composer on this paragraph.
    Comment,
    /// 位置链接: a location link to this paragraph, copied.
    PositionLink,
}

impl SlashAction {
    pub const ALL: [SlashAction; 4] = [
        SlashAction::Mention,
        SlashAction::Todo,
        SlashAction::Comment,
        SlashAction::PositionLink,
    ];

    fn label(self, s: &EditorFileStrings) -> SharedString {
        match self {
            SlashAction::Mention => &s.slash_entry_link,
            SlashAction::Todo => &s.slash_todo,
            SlashAction::Comment => &s.slash_comment,
            SlashAction::PositionLink => &s.slash_position_link,
        }
        .clone()
    }

    fn words(self) -> &'static [&'static str] {
        match self {
            SlashAction::Mention => &[
                "@", "mention", "link", "entry", "条目", "人物", "要素", "链接",
            ],
            SlashAction::Todo => &["todo", "task", "待办"],
            SlashAction::Comment => &["comment", "note", "批注"],
            SlashAction::PositionLink => &["location", "link", "位置链接"],
        }
    }

    fn icon(self) -> Icon {
        match self {
            SlashAction::Mention => Icon::NameSeal,
            SlashAction::Todo => Icon::ChecklistPlus,
            SlashAction::Comment => Icon::CommentPlus,
            SlashAction::PositionLink => Icon::KnotLinks,
        }
    }
}

/// The marker 「待办」 puts at a paragraph's start (the typed-marker rule
/// of [`crate::todo`]).
pub const TODO_MARKER: &str = "待办：";

/// A row of an open picker.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuRow {
    /// Link to `target` under `name` (an alias is a row of its own), in
    /// the picker's `group` (要素, 章节, 构想).
    Link {
        name: String,
        target: LinkTarget,
        group: entity_links::NameGroup,
    },
    /// 「创建条目「name」」.
    CreateEntry(String),
    Format(Format),
    Insert(Insert),
    Action(SlashAction),
    /// An image or PDF material to embed (插入素材…).
    Material {
        id: String,
        title: String,
        pdf: bool,
    },
    /// A row that only says something (no materials yet).
    Nothing(&'static str),
}

/// The groups of the slash menu's rows, a line between two.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SlashGroup {
    /// [`Format::group`].
    Format(usize),
    Insert,
    Own,
}

impl MenuRow {
    fn slash_group(&self) -> Option<SlashGroup> {
        Some(match self {
            MenuRow::Format(f) => SlashGroup::Format(f.group()),
            MenuRow::Insert(_) => SlashGroup::Insert,
            MenuRow::Action(_) => SlashGroup::Own,
            _ => return None,
        })
    }

    /// A slash menu row's icon, its name, and what else finds it.
    fn of_slash(
        &self,
        s: &EditorFileStrings,
    ) -> Option<(Icon, SharedString, &'static [&'static str])> {
        Some(match self {
            MenuRow::Format(f) => (f.icon(), f.label(s), f.words()),
            MenuRow::Insert(i) => (i.icon(), i.label(s), i.words()),
            MenuRow::Action(a) => (a.icon(), a.label(s), a.words()),
            _ => return None,
        })
    }
}

/// The paragraphs of `doc` that `range` covers some of; the caret's for an
/// empty one.
fn lines_of(doc: &gpui_prose::ProseDoc, range: &Range<usize>) -> std::ops::RangeInclusive<usize> {
    let (first, _) = doc.locate(range.start);
    let (mut last, inner) = doc.locate(range.end);
    // Up to a paragraph's very start is none of it.
    if !range.is_empty() && inner == 0 && last > first {
        last -= 1;
    }
    first..=last.min(doc.visible_lines().saturating_sub(1)).max(first)
}

/// Puts a rule where the caret is, `at`: an empty paragraph of its own.
/// Where the caret goes on, after it.
fn put_rule(doc: &mut gpui_prose::ProseDoc, at: usize) -> usize {
    let ix = doc.line_of(at);
    let start = doc.line_start(ix);
    let end = start + doc.line(ix).chars;
    let rule_ix = if start == end {
        ix
    } else if at == start {
        doc.split(at, ORIGIN_USER);
        ix
    } else if at == end {
        doc.split(at, ORIGIN_USER);
        ix + 1
    } else {
        doc.split(at, ORIGIN_USER);
        doc.split(doc.line_start(ix + 1), ORIGIN_USER);
        ix + 1
    };
    // A paragraph after it for the caret. Splitting moves the paragraph's
    // own newline (its attributes) down, so every attribute is set after the
    // splits.
    if rule_ix + 1 >= doc.visible_lines() {
        let end = doc.line_start(rule_ix) + doc.line(rule_ix).chars;
        doc.split(end, ORIGIN_USER);
    }
    for key in [
        block::HEADING,
        block::QUOTE,
        block::LIST,
        block::LIST_LEVEL,
        block::CHECKED,
        block::TODO,
        block::CODE_BLOCK,
        block::CALLOUT,
    ] {
        doc.set_block_attr(rule_ix, key, None, ORIGIN_USER);
    }
    doc.set_block_attr(rule_ix, block::RULE, Some(true.into()), ORIGIN_USER);
    let next = rule_ix + 1;
    doc.set_block_attr(next, block::RULE, None, ORIGIN_USER);
    doc.line_start(next)
}

/// The paragraph a slash menu is called in.
#[derive(Clone, Copy)]
struct CalledOn {
    /// A code block's line.
    code: bool,
    /// It has words, beside what calls the menu.
    words: bool,
}

/// The open picker: where its trigger is and what it offers.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenMenu {
    pub kind: MenuKind,
    pub chapter: usize,
    /// The trigger character's offset in the chapter.
    pub at: usize,
    /// What was typed after the trigger.
    pub query: String,
    pub rows: Vec<MenuRow>,
    pub selected: usize,
}

/// Finds a picker trigger in a paragraph's text before the caret: the kind,
/// the trigger's offset in `before` (characters), and the query after it.
/// A slash is one only at the paragraph's start or after a space: inside
/// what is written (60km/h, 上/下, an address) it is a character like any
/// other, and Enter after it is Enter.
pub fn trigger(before: &str) -> Option<(MenuKind, usize, String)> {
    let chars: Vec<char> = before.chars().collect();
    let mut query = Vec::new();
    for (ix, &c) in chars.iter().enumerate().rev() {
        let kind = match c {
            '@' | '＠' => Some(MenuKind::Mention),
            '/' | '／' => Some(MenuKind::Slash),
            _ => None,
        };
        if let Some(kind) = kind {
            let before = ix.checked_sub(1).map(|ix| chars[ix]);
            let inside = match kind {
                MenuKind::Mention => before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '@'),
                _ => before.is_some_and(|c| !c.is_whitespace()),
            };
            if inside {
                return None;
            }
            query.reverse();
            return Some((kind, ix, query.into_iter().collect()));
        }
        if c.is_whitespace() || query.len() >= MAX_QUERY {
            return None;
        }
        query.push(c);
    }
    None
}

/// What the assist tells its view.
#[derive(Clone, Debug, PartialEq)]
pub enum AssistEvent {
    /// The selection bar's 添加批注 (or the slash menu's 批注, on the
    /// paragraph): the host opens its comment composer on `range` of
    /// chapter `chapter`.
    Comment { chapter: usize, range: Range<usize> },
    /// The slash menu's 位置链接 put `link` on the clipboard.
    LinkCopied { chapter: usize, link: String },
    /// A plain click on a live entity link in chapter `chapter`: the host
    /// opens `target` (a preview tab, as the 0.1 client did).
    OpenLink {
        chapter: usize,
        target: LinkTarget,
        module: Option<String>,
    },
    /// The slash menu's 表格 (a material note): a table at the caret.
    InsertTable { chapter: usize },
    /// 建立 in the relation composer placed a pair in relation row `row`
    /// (`relation_row.create_pair`, which also answers an existing pair's
    /// row): the host shows that row in the right column.
    RelationPlaced { row: String },
    /// 插入素材…: material `material` embedded at the caret. `chapter` is
    /// the chapter the menu was opened in; the caret may have left it while
    /// the system's file window was open (`BookEditor::insert_material` says
    /// where the file goes then).
    InsertMaterial { chapter: usize, material: String },
    /// The link card's 「自动链接」: the host turns entry `entry`'s own
    /// switch to `on` (`entry.set_auto_link`, `kernel-v5.md` §16) and says
    /// so when the book refuses it.
    AutoLink { entry: String, on: bool },
}

#[derive(Clone, Debug)]
struct MentionAsset {
    id: String,
    name: String,
    pdf: bool,
    initials: crate::pinyin::Initials,
}

#[derive(Clone, Debug)]
struct PickerAsset {
    id: String,
    name: String,
    pdf: bool,
    folder: Option<String>,
    thumb: Option<PathBuf>,
}

struct MaterialPickerState {
    search: Entity<TextField>,
    _search_sub: Subscription,
    query: String,
    folder: Option<String>,
    assets: Vec<PickerAsset>,
    folders: Vec<AssetFolderInfo>,
}

/// Which editor surface an [`Assist`] serves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AssistProfile {
    /// Full prose / material-note editor (all block/note/action choices, file
    /// mentions, link hover cards, relation arcs).
    #[default]
    Full,
    /// Compact comment editor: comment-allowed slash & selection-bar actions,
    /// entry-only `@` mentions via [`entity_links::EntrySearch`], no file
    /// mentions, link cards, or relation overlays.
    Comment,
}

struct CommentMentionIndex {
    search: entity_links::EntrySearch,
    titles: std::collections::BTreeMap<String, String>,
}

/// Which words are selected: their document and place, from where to where.
type Selected = [usize; 4];

fn selected(sel: &gpui_prose::input::Selection) -> Selected {
    [sel.anchor_chapter, sel.anchor, sel.chapter, sel.head]
}

/// Where the selection bar is drawn.
#[derive(Default)]
struct BarAt {
    /// Its corner, as last drawn.
    drawn: Option<Point<Pixels>>,
    /// It stays there until the words are drawn again.
    held: bool,
    /// How far from its own place beside them it has stayed.
    off: Point<Pixels>,
}

/// The pickers, automatic links and selection bar of one editor.
pub struct Assist {
    ws: Option<Workspace>,
    book: String,
    profile: AssistProfile,
    /// Entry excluded from `@` mentions and automatic links when `docs` is empty
    /// (comment editor attached to an entry).
    owner_entry: Option<String>,
    /// Each chapter's prose document (`node:<id>`, …), in the editor's order.
    docs: Vec<String>,
    editor: Entity<ProseEditor>,
    extension: Option<Rc<crate::links::DriftingExtension>>,
    assist_origin: Rc<Cell<gpui::Point<Pixels>>>,
    names: Option<Rc<NameIndex>>,
    /// Every live entry's names, for the @ picker (`kernel-v5.md` §16: it
    /// lists the book's live entries whatever their 「自动链接」).
    mention_names: Option<Rc<NameIndex>>,
    comment_mentions: Option<CommentMentionIndex>,
    mention_assets: Option<Vec<MentionAsset>>,
    material_picker: Option<MaterialPickerState>,
    /// How many times `asset.list` ran for the slash file picker (for tests;
    /// `v5-tracks.md` §T5 requires once per picker open, never inside `render`).
    pub material_list_calls: usize,
    /// How many times the book's names were dropped to be read again (for
    /// tests).
    pub names_dropped: usize,
    auto_links: bool,
    entity_link_interactive: bool,
    /// Paragraphs typed in since the last automatic-link pass: chapter, block
    /// id, and the line index when it has none.
    pending: Vec<(usize, Option<String>, usize)>,
    link_task: Option<Task<()>>,
    /// Each chapter's author undo count after the last event (an undo
    /// lowers it).
    undo_counts: Vec<usize>,
    /// Each chapter's paragraph count after the last event (Enter raises
    /// it).
    line_counts: Vec<usize>,
    menu: Option<OpenMenu>,
    /// The menu opened at a new trigger since it was last drawn.
    menu_fresh: bool,
    menu_scroll: gpui::ScrollHandle,
    /// The menu's current row is to be scrolled to.
    menu_bring: bool,
    /// The caret paragraph's link runs as they were before the next edit:
    /// chapter, block id, line, and `(target, text)` of each run.
    before: Option<BeforeEdit>,
    /// A trigger the author closed with Esc: chapter and offset.
    dismissed: Option<(usize, usize)>,
    bar: Option<(usize, Range<usize>)>,
    /// The selection the bar shows for runs across chapters: it sits over
    /// one chapter's part, and what writes to one chapter only (引用, 添加批注)
    /// is greyed.
    /// What was selected as it came.
    bar_for: Option<Selected>,
    bar_at: BarAt,
    bar_across: bool,
    bar_task: Option<Task<()>>,
    /// The assist's own edit is running (its events are not the author's).
    writing: bool,
    _editor_events: Subscription,
    /// The link decoration under the pointer: chapter and decoration id.
    pointed_link: Option<(usize, SharedString)>,
    /// The open link card, and the link it is for.
    card: Option<OpenCard>,
    card_task: Option<Task<()>>,
    over_card: bool,
    _decor_events: Subscription,
    /// The document is a material note: the note's slash entries, the
    /// bar's 高亮.
    note: bool,
    /// A whole-book view's chapters, each as [`Self::note`] is for a
    /// chapter editor's document ([`Self::set_chapter_notes`]).
    chapter_notes: Vec<bool>,
    entry_label: Option<SharedString>,
    /// Relations in the prose: lines between linked names, the card's
    /// 「建关系」 and its composer ([`relate`]).
    relate: relate::Relate,
    /// The chapter the input method is composing in, as last told to its
    /// document's session ([`Self::follow_composition`]).
    composing: Option<usize>,
    _composition: Subscription,
    /// What only the phone keeps ([`phone`]).
    phone: phone::PhoneState,
}

/// A paragraph's links before an edit: chapter, block id, line, and
/// `(target, text)` of each run.
type BeforeEdit = (usize, Option<String>, usize, Vec<(String, String)>);

/// A link's hover card that is open.
#[derive(Clone, Debug)]
struct OpenCard {
    chapter: usize,
    id: SharedString,
    facts: crate::link_card::CardFacts,
}

impl EventEmitter<AssistEvent> for Assist {}

impl Assist {
    pub fn new(
        ws: Workspace,
        book: &str,
        editor: Entity<ProseEditor>,
        docs: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Assist {
        let events = cx.subscribe_in(&editor, window, |this, _, event, window, cx| {
            this.on_editor(event, window, cx)
        });
        let decor_events = Self::watch_decorations(&editor, window, cx);
        let composition = cx.observe(&editor, |this, _, cx| this.follow_composition(cx));
        let undo_counts = Self::counts(&editor, cx);
        let line_counts = Self::lines(&editor, cx);
        let mut assist = Assist {
            ws: Some(ws),
            book: book.to_owned(),
            profile: AssistProfile::Full,
            owner_entry: None,
            docs,
            editor,
            extension: None,
            assist_origin: Rc::new(Cell::new(point(px(0.), px(0.)))),
            names: None,
            mention_names: None,
            comment_mentions: None,
            mention_assets: None,
            material_picker: None,
            material_list_calls: 0,
            names_dropped: 0,
            auto_links: true,
            entity_link_interactive: true,
            pending: Vec::new(),
            link_task: None,
            undo_counts,
            line_counts,
            menu: None,
            menu_fresh: false,
            menu_scroll: Default::default(),
            menu_bring: false,
            before: None,
            dismissed: None,
            bar: None,
            bar_for: None,
            bar_at: Default::default(),
            bar_across: false,
            bar_task: None,
            writing: false,
            note: false,
            chapter_notes: Vec::new(),
            entry_label: None,
            _editor_events: events,
            pointed_link: None,
            card: None,
            card_task: None,
            over_card: false,
            _decor_events: decor_events,
            relate: relate::Relate::new(),
            composing: None,
            _composition: composition,
            phone: Default::default(),
        };
        assist.watch_relation_focus(window, cx);
        // What the book is called now: new names are told from these.
        assist.names();
        assist
    }

    /// Creates an [`Assist`] configured in [`AssistProfile::Comment`] for an
    /// in-memory [`crate::comment::CommentEditor`]: no `SessionSource` or
    /// `docs` required, entry-only `@` mentions via [`entity_links::EntrySearch`],
    /// and comment-allowed `/` menu and selection bar items only.
    pub fn for_comment(
        ws: Option<Workspace>,
        book: Option<String>,
        owner_entry: Option<String>,
        editor: Entity<ProseEditor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Assist {
        let events = cx.subscribe_in(&editor, window, |this, _, event, window, cx| {
            this.on_editor(event, window, cx)
        });
        let decor_events = Self::watch_decorations(&editor, window, cx);
        let composition = cx.observe(&editor, |this, _, cx| this.follow_composition(cx));
        let undo_counts = Self::counts(&editor, cx);
        let line_counts = Self::lines(&editor, cx);
        let auto_links = ws.as_ref().is_some_and(Workspace::auto_links);
        phone::is_a_comment(cx);
        Assist {
            ws,
            book: book.unwrap_or_default(),
            profile: AssistProfile::Comment,
            owner_entry,
            docs: Vec::new(),
            editor,
            extension: None,
            assist_origin: Rc::new(Cell::new(point(px(0.), px(0.)))),
            names: None,
            mention_names: None,
            comment_mentions: None,
            mention_assets: None,
            material_picker: None,
            material_list_calls: 0,
            names_dropped: 0,
            auto_links,
            entity_link_interactive: false,
            pending: Vec::new(),
            link_task: None,
            undo_counts,
            line_counts,
            menu: None,
            menu_fresh: false,
            menu_scroll: Default::default(),
            menu_bring: false,
            before: None,
            dismissed: None,
            bar: None,
            bar_for: None,
            bar_at: Default::default(),
            bar_across: false,
            bar_task: None,
            writing: false,
            note: false,
            chapter_notes: Vec::new(),
            entry_label: None,
            _editor_events: events,
            pointed_link: None,
            card: None,
            card_task: None,
            over_card: false,
            _decor_events: decor_events,
            relate: relate::Relate::new(),
            composing: None,
            _composition: composition,
            phone: Default::default(),
        }
    }

    pub fn profile(&self) -> AssistProfile {
        self.profile
    }

    /// Whether any assist popup, selection bar, hover card, or relation composer is open.
    pub fn has_overlay(&self) -> bool {
        self.menu.is_some() || self.bar.is_some() || self.card.is_some() || self.relate.composing()
    }

    /// Resets transient picker/bar/undo tracking after the editor's source is
    /// programmatically replaced (e.g. `CommentEditor::set_rich`).
    pub fn reset_state(&mut self, cx: &mut Context<Self>) {
        self.undo_counts = Self::counts(&self.editor, cx);
        self.line_counts = Self::lines(&self.editor, cx);
        self.pending.clear();
        self.link_task = None;
        self.menu = None;
        self.material_picker = None;
        self.dismissed = None;
        self.before = None;
        self.hide_bar();
        self.close_card();
        cx.notify();
    }

    fn watch_decorations(
        editor: &Entity<ProseEditor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.subscribe_in(
            editor,
            window,
            |this, _, event: &DecorationEvent, window, cx| this.on_decoration(event, window, cx),
        )
    }

    fn lines(editor: &Entity<ProseEditor>, cx: &App) -> Vec<usize> {
        editor
            .read(cx)
            .book()
            .chapters
            .iter()
            .map(|c| c.doc.visible_lines())
            .collect()
    }

    fn counts(editor: &Entity<ProseEditor>, cx: &App) -> Vec<usize> {
        editor
            .read(cx)
            .book()
            .chapters
            .iter()
            .map(|c| c.doc.undo_count())
            .collect()
    }

    /// Follows a new editor (the view switched or rebuilt it).
    pub fn attach(
        &mut self,
        editor: Entity<ProseEditor>,
        docs: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self._editor_events = cx.subscribe_in(&editor, window, |this, _, event, window, cx| {
            this.on_editor(event, window, cx)
        });
        self._decor_events = Self::watch_decorations(&editor, window, cx);
        // The old editor's composition is no longer this assist's to tell.
        let composing = self.composing.take();
        self.tell_composing(composing, false, cx);
        self._composition = cx.observe(&editor, |this, _, cx| this.follow_composition(cx));
        self.pointed_link = None;
        self.close_card();
        self.drop_compose();
        self.undo_counts = Self::counts(&editor, cx);
        self.line_counts = Self::lines(&editor, cx);
        self.editor = editor;
        self.docs = docs;
        self.pending.clear();
        self.link_task = None;
        self.menu = None;
        self.material_picker = None;
        self.dismissed = None;
        self.hide_bar();
        cx.notify();
    }

    /// Tells the document the input method is composing in that it is, and
    /// the one it stopped composing in that it is not: the links a switch
    /// turned on asks for wait until the composition ends (F3's
    /// `autolink::backfill`, `ProseSession::set_composing`).
    fn follow_composition(&mut self, cx: &mut Context<Self>) {
        let now = self.editor.read(cx).composition().map(|c| c.chapter);
        if now == self.composing {
            return;
        }
        self.tell_composing(self.composing, false, cx);
        self.tell_composing(now, true, cx);
        self.composing = now;
        if now.is_some() {
            dr_ui::text_menu::hide(cx);
        }
    }

    fn tell_composing(&self, chapter: Option<usize>, on: bool, cx: &App) {
        let Some(chapter) = chapter else { return };
        if let Some(source) = self
            .editor
            .read(cx)
            .book()
            .chapters
            .get(chapter)
            .and_then(|c| c.doc.source_as::<crate::source::SessionSource>())
        {
            source.session().set_composing(on);
        }
    }

    pub fn set_extension(&mut self, ext: Rc<crate::links::DriftingExtension>) {
        self.extension = Some(ext);
    }

    /// The book's names changed (an element made or renamed, an alias, a
    /// chapter …): they are read again when next needed. Linking a new
    /// name in the text already written is the command's (F3's
    /// `autolink`); its links reach this editor as someone else's write.
    pub fn invalidate_names(&mut self, cx: &mut Context<Self>) {
        self.relate.invalidate();
        self.names = None;
        self.mention_names = None;
        self.comment_mentions = None;
        self.mention_assets = None;
        self.names_dropped += 1;
        cx.notify();
    }

    /// The setting `editor.auto_entity_links`.
    pub fn set_auto_links(&mut self, on: bool) {
        self.auto_links = on;
        if !on {
            self.pending.clear();
            self.link_task = None;
        }
    }

    /// The setting `editor.entity_link_interactive`.
    pub fn set_entity_link_interactive(&mut self, on: bool) {
        self.entity_link_interactive = on;
        if !on {
            self.pointed_link = None;
            self.close_card();
        }
    }

    pub fn menu(&self) -> Option<&OpenMenu> {
        self.menu.as_ref()
    }

    /// The document is a material note (its slash entries, the bar's 高亮).
    pub fn set_note(&mut self, note: bool) {
        self.note = note;
    }

    pub fn is_note(&self) -> bool {
        self.note
    }

    /// A whole-book view: whether each chapter (in the editor's order)
    /// follows its level's format shortcuts, so a chapter's slash menu is
    /// the one [`Self::set_note`] gives the same document in a chapter
    /// editor. A chapter past the list goes by [`Self::set_note`].
    pub fn set_chapter_notes(&mut self, notes: Vec<bool>) {
        self.chapter_notes = notes;
    }

    /// Whether chapter `chapter` is a note ([`Self::set_note`],
    /// [`Self::set_chapter_notes`]).
    fn note_in(&self, chapter: usize) -> bool {
        self.chapter_notes
            .get(chapter)
            .copied()
            .unwrap_or(self.note)
    }

    pub fn set_entry_label(&mut self, label: SharedString) {
        self.entry_label = Some(label);
    }

    /// The selection the bar shows for, if it shows.
    pub fn bar(&self) -> Option<&(usize, Range<usize>)> {
        self.bar.as_ref()
    }

    fn names(&mut self) -> Option<Rc<NameIndex>> {
        if self.names.is_none() {
            let ws = self.ws.as_ref()?;
            if self.book.is_empty() {
                return None;
            }
            match NameIndex::load(ws, &self.book, &[]) {
                Ok(names) => self.names = Some(Rc::new(names)),
                Err(e) => log::warn!("dr-editor: names of {}: {e}", self.book),
            }
        }
        self.names.clone()
    }

    /// Every live entry's names for the @ picker, read once until the book's
    /// names change.
    fn mention_names(&mut self) -> Option<Rc<NameIndex>> {
        if self.mention_names.is_none() {
            let ws = self.ws.as_ref()?;
            if self.book.is_empty() {
                return None;
            }
            match ws.book_mention_names(&self.book) {
                Ok(names) => {
                    let groups = names
                        .iter()
                        .map(|n| (n.target.id.clone(), entity_links::NameGroup::Entry))
                        .collect();
                    self.mention_names = Some(Rc::new(NameIndex::new(names).with_groups(groups)));
                }
                Err(e) => log::warn!("dr-editor: entries of {}: {e}", self.book),
            }
        }
        self.mention_names.clone()
    }

    fn comment_mention_rows(&mut self, chapter: usize, query: &str) -> Vec<MenuRow> {
        if self.comment_mentions.is_none() {
            let Some(ws) = self.ws.as_ref() else {
                return Vec::new();
            };
            if self.book.is_empty() {
                return Vec::new();
            }
            let own = self.own_id(chapter).map(str::to_owned);
            let raw = match ws.book_mention_names(&self.book) {
                Ok(names) => names,
                Err(e) => {
                    log::warn!("dr-editor: comment mention entries of {}: {e}", self.book);
                    return Vec::new();
                }
            };
            let mut by_id: std::collections::BTreeMap<String, (String, Vec<String>)> =
                std::collections::BTreeMap::new();
            for item in raw {
                if item.target.kind != dr_model::kind::EntityKind::Entry {
                    continue;
                }
                if own.as_deref() == Some(item.target.id.as_str()) {
                    continue;
                }
                let name = item.name.trim();
                if name.is_empty() {
                    continue;
                }
                match by_id.entry(item.target.id) {
                    std::collections::btree_map::Entry::Vacant(slot) => {
                        slot.insert((name.to_owned(), Vec::new()));
                    }
                    std::collections::btree_map::Entry::Occupied(mut slot) => {
                        let (title, aliases) = slot.get_mut();
                        if title != name && !aliases.iter().any(|a| a == name) {
                            aliases.push(name.to_owned());
                        }
                    }
                }
            }
            let mut titles = std::collections::BTreeMap::new();
            let mut search_entries = Vec::with_capacity(by_id.len());
            for (id, (title, aliases)) in by_id {
                titles.insert(id.clone(), title.clone());
                search_entries.push((id, title, aliases));
            }
            self.comment_mentions = Some(CommentMentionIndex {
                search: entity_links::EntrySearch::new(search_entries),
                titles,
            });
        }
        let Some(index) = self.comment_mentions.as_ref() else {
            return Vec::new();
        };
        index
            .search
            .search(query, index.titles.keys().map(String::as_str))
            .into_iter()
            .take(MAX_ROWS)
            .filter_map(|id| {
                let title = index.titles.get(id)?;
                Some(MenuRow::Link {
                    name: title.clone(),
                    target: LinkTarget::new(dr_model::kind::EntityKind::Entry, id),
                    group: entity_links::NameGroup::Entry,
                })
            })
            .collect()
    }

    /// The target id of chapter `chapter`'s own document (never linked).
    fn own_id(&self, chapter: usize) -> Option<&str> {
        if let Some(owner) = self.owner_entry.as_deref() {
            return Some(owner);
        }
        let doc = self.docs.get(chapter)?;
        let (_, id) = doc.split_once(':')?;
        Some(if doc.starts_with("body:") {
            id.split('/').next().unwrap_or(id)
        } else {
            id
        })
    }

    // ----- the editor's events -------------------------------------------------------

    fn on_editor(&mut self, event: &EditorEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.writing {
            return;
        }
        match event {
            EditorEvent::Edited { chapter } => {
                let chapter = *chapter;
                // The system's menu was for what stood there.
                dr_ui::text_menu::hide(cx);
                self.close_card();
                let now = self.editor.read(cx).book().chapters[chapter]
                    .doc
                    .undo_count();
                let before = self.undo_counts.get(chapter).copied().unwrap_or(now);
                if let Some(c) = self.undo_counts.get_mut(chapter) {
                    *c = now;
                }
                if self.bar_stands(cx) {
                    self.hold_bar(cx);
                } else {
                    self.hide_bar();
                }
                if now < before {
                    // An undo: nothing of it is the author's typing.
                    self.line_counts = Self::lines(&self.editor, cx);
                    self.menu = None;
                    self.material_picker = None;
                    cx.notify();
                    return;
                }
                self.repair(chapter, window, cx);
                self.note_typing(chapter, window, cx);
                self.update_menu(cx);
            }
            EditorEvent::SelectionChanged => {
                self.note_before(cx);
                self.update_menu(cx);
                if !self.bar_stands(cx) {
                    self.schedule_bar(window, cx);
                }
                self.phone_changed(window, cx);
            }
            EditorEvent::HandleLeft => self.offer_menu(window, cx),
            _ => {}
        }
    }

    // ----- automatic links and repair -----------------------------------------------

    fn repair(&mut self, chapter: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(names) = self.names() else { return };
        let (line_ix, caret, edits) = {
            let e = self.editor.read(cx);
            let sel = e.selection();
            if sel.chapter != chapter || !sel.is_empty() || e.composition().is_some() {
                return;
            }
            let doc = &e.book().chapters[chapter].doc;
            let line_ix = doc.line_of(sel.head);
            let line = doc.line(line_ix);
            let caret = sel.head - doc.line_start(line_ix);
            let runs = entity_links::link_runs(line);
            // The paragraph's runs before this edit, if they were noted.
            let before: &[(String, String)] = match &self.before {
                Some((c, bid, l, runs))
                    if *c == chapter
                        && (bid.is_some() && bid.as_deref() == line.bid()
                            || bid.is_none() && *l == line_ix) =>
                {
                    runs
                }
                _ => &[],
            };
            (line_ix, caret, {
                let edits = entity_links::repairs(&line.text, &runs, caret, &names, before);
                entity_links::protect_v3(line, edits)
            })
        };
        let _ = caret;
        if edits.is_empty() {
            return;
        }
        self.write(chapter, HostStep::JoinLast, window, cx, move |doc| {
            entity_links::apply(doc, line_ix, &edits);
            None
        });
    }

    /// Notes the caret paragraph's links, for the next edit's repair.
    fn note_before(&mut self, cx: &App) {
        let e = self.editor.read(cx);
        let sel = e.selection();
        let Some(c) = e.book().chapters.get(sel.chapter) else {
            return;
        };
        let doc = &c.doc;
        let line_ix = doc.line_of(sel.head);
        let line = doc.line(line_ix);
        let runs = entity_links::link_runs(line);
        self.before = Some((
            sel.chapter,
            line.bid().map(str::to_owned),
            line_ix,
            entity_links::run_texts(&line.text, &runs),
        ));
    }

    fn note_typing(&mut self, chapter: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.auto_links {
            self.line_counts = Self::lines(&self.editor, cx);
            return;
        }
        let e = self.editor.read(cx);
        let sel = e.selection();
        if sel.chapter != chapter {
            return;
        }
        let doc = &e.book().chapters[chapter].doc;
        let line_ix = doc.line_of(sel.head);
        let bid = doc.line(line_ix).bid().map(str::to_owned);
        // Enter split a paragraph, or a paste brought several: every
        // paragraph the edit added above the caret's was typed in too (and a
        // block id may have moved down with its paragraph's end).
        let lines = doc.visible_lines();
        let added = self
            .line_counts
            .get(chapter)
            .map_or(0, |&before| lines.saturating_sub(before));
        if let Some(c) = self.line_counts.get_mut(chapter) {
            *c = lines;
        }
        let above = (1..=added.min(line_ix))
            .map(|k| line_ix - k)
            .map(|ix| (chapter, doc.line(ix).bid().map(str::to_owned), ix));
        for entry in std::iter::once((chapter, bid, line_ix)).chain(above) {
            if !self.pending.contains(&entry) {
                self.pending.push(entry);
            }
        }
        self.link_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(LINK_DELAY).await;
            this.update_in(cx, |this, window, cx| this.link_pass(window, cx))
                .ok();
        }));
    }

    /// Writes the automatic links of the paragraphs typed in.
    pub fn link_pass(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.link_task = None;
        let Some(names) = self.names() else {
            self.pending.clear();
            return;
        };
        let pending = std::mem::take(&mut self.pending);
        let mut later = Vec::new();
        for (chapter, bid, line_hint) in pending {
            let plan = {
                let e = self.editor.read(cx);
                if e.composition().is_some_and(|c| c.chapter == chapter) {
                    later.push((chapter, bid, line_hint));
                    continue;
                }
                let Some(c) = e.book().chapters.get(chapter) else {
                    continue;
                };
                let doc = &c.doc;
                let line_ix = match &bid {
                    Some(b) => doc.line_by_bid(b),
                    None => (line_hint < doc.visible_lines()).then_some(line_hint),
                };
                let Some(line_ix) = line_ix else { continue };
                let line = doc.line(line_ix);
                let runs = entity_links::link_runs(line);
                let own = self.own_id(chapter);
                let edits: Vec<_> = entity_links::autolink(&line.text, &runs, &names)
                    .into_iter()
                    .filter(|edit| match edit {
                        entity_links::LinkEdit::Link { target, .. } => {
                            Some(target.id.as_str()) != own
                        }
                        _ => true,
                    })
                    .collect();
                let edits = { entity_links::protect_v3(line, edits) };
                (line_ix, edits)
            };
            let (line_ix, edits) = plan;
            if edits.is_empty() {
                continue;
            }
            self.write(chapter, HostStep::JoinLast, window, cx, move |doc| {
                entity_links::apply(doc, line_ix, &edits);
                None
            });
        }
        if !later.is_empty() {
            self.pending = later;
            self.link_task = Some(cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(LINK_DELAY).await;
                this.update_in(cx, |this, window, cx| this.link_pass(window, cx))
                    .ok();
            }));
        }
    }

    /// An edit of the assist's own, folded in like the author's.
    fn write(
        &mut self,
        chapter: usize,
        step: HostStep,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut gpui_prose::ProseDoc) -> Option<usize>,
    ) -> bool {
        self.writing = true;
        let done = self
            .editor
            .update(cx, |e, cx| e.edit_chapter(chapter, step, window, cx, f));
        self.writing = false;
        self.undo_counts = Self::counts(&self.editor, cx);
        self.line_counts = Self::lines(&self.editor, cx);
        self.note_before(cx);
        done
    }

    // ----- pickers ------------------------------------------------------------------

    fn update_menu(&mut self, cx: &mut Context<Self>) {
        // The material picker has no trigger in the text: it stays while
        // the caret stays where it opened, and anything else closes it.
        if let Some(m) = self.menu.as_ref().filter(|m| m.kind == MenuKind::Material) {
            let e = self.editor.read(cx);
            let sel = e.selection();
            if e.composition().is_none()
                && sel.is_empty()
                && sel.chapter == m.chapter
                && sel.head == m.at
            {
                return;
            }
            self.menu = None;
            self.material_picker = None;
            cx.notify();
            return;
        }
        let found = {
            let e = self.editor.read(cx);
            if e.composition().is_some() {
                // The query is being composed: keep the menu as it is.
                return;
            }
            let sel = e.selection();
            if !sel.is_empty() {
                None
            } else {
                let doc = &e.book().chapters[sel.chapter].doc;
                let line_ix = doc.line_of(sel.head);
                let start = doc.line_start(line_ix);
                let line = doc.line(line_ix);
                let before: String = line.text.chars().take(sel.head - start).collect();
                trigger(&before).map(|(kind, at, query)| {
                    let rest = (line.text.chars().take(at))
                        .chain(line.text.chars().skip(sel.head - start));
                    let on = CalledOn {
                        code: line.block.get(block::CODE_BLOCK).is_some(),
                        words: rest.into_iter().any(|c| !c.is_whitespace()),
                    };
                    (kind, sel.chapter, start + at, query, on)
                })
            }
        };
        let Some((kind, chapter, at, query, on)) = found else {
            self.dismissed = None;
            self.material_picker = None;
            if self.menu.take().is_some() {
                cx.notify();
            }
            return;
        };
        if self.dismissed == Some((chapter, at)) {
            return;
        }
        let rows = self.rows(kind, chapter, &query, on, cx);
        let selected = match &self.menu {
            Some(m) if m.chapter == chapter && m.at == at && m.query == query => {
                m.selected.min(rows.len().saturating_sub(1))
            }
            _ => {
                self.menu_bring = true;
                0
            }
        };
        self.menu_fresh |= !self
            .menu
            .as_ref()
            .is_some_and(|m| m.chapter == chapter && m.at == at);
        self.menu = (!rows.is_empty()).then_some(OpenMenu {
            kind,
            chapter,
            at,
            query,
            rows,
            selected,
        });
        cx.notify();
    }

    /// The slash menu's rows: every way to style text as [`Format`] lists
    /// them (no alignment on a code block's line), what can be put in, then
    /// Drifting's own. A comment has the formats it can keep and a link to
    /// an entry; a material note is not a place for a TODO or a link to one;
    /// a paragraph with no words has nothing to comment on.
    fn slash_rows(
        &self,
        chapter: usize,
        query: &str,
        on: CalledOn,
        s: &EditorFileStrings,
    ) -> Vec<MenuRow> {
        let paragraphs = Format::paragraphs(self.profile)
            .flatten()
            .filter(|f| !(on.code && f.aligns()));
        let formats = paragraphs.chain(Format::WORDS).map(MenuRow::Format);
        let (inserts, actions): (&[Insert], &[SlashAction]) = match self.profile {
            AssistProfile::Comment => (&[], &[SlashAction::Mention]),
            AssistProfile::Full if self.note_in(chapter) => {
                (&Insert::ALL, &[SlashAction::Mention, SlashAction::Comment])
            }
            AssistProfile::Full => (&Insert::ALL, &SlashAction::ALL),
        };
        let mut rows: Vec<(bool, MenuRow)> = formats
            .chain(inserts.iter().copied().map(MenuRow::Insert))
            .chain(actions.iter().copied().map(MenuRow::Action))
            .filter(|row| on.words || *row != MenuRow::Action(SlashAction::Comment))
            .filter_map(|row| {
                let (_, label, words) = row.of_slash(s)?;
                let exact = label.to_lowercase() == query.to_lowercase();
                formats::found(&label, words, query).then_some((!exact, row))
            })
            .collect();
        // The one called just that comes first.
        rows.sort_by_key(|(other, _)| *other);
        rows.into_iter().map(|(_, row)| row).collect()
    }

    fn rows(
        &mut self,
        kind: MenuKind,
        chapter: usize,
        query: &str,
        on: CalledOn,
        cx: &App,
    ) -> Vec<MenuRow> {
        match kind {
            MenuKind::Slash => self.slash_rows(chapter, query, on, &crate::file_host::strings(cx)),
            MenuKind::Material => self.filtered_material_rows(),
            MenuKind::Mention => {
                if self.profile == AssistProfile::Comment {
                    return self.comment_mention_rows(chapter, query);
                }
                let own = self.own_id(chapter).map(str::to_owned);
                let mut rows: Vec<MenuRow> = self
                    .mention_names()
                    .map(|names| {
                        names
                            .search(query, MAX_ROWS + 1)
                            .into_iter()
                            .filter(|(_, t, _)| Some(&t.id) != own.as_ref())
                            .take(MAX_ROWS)
                            .map(|(name, target, group)| MenuRow::Link {
                                name,
                                target,
                                group,
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                let asset_matches = self.search_mention_assets(query);
                if !asset_matches.is_empty() {
                    if rows.len() + asset_matches.len() > MAX_ROWS {
                        let reserve = asset_matches.len().min(8);
                        rows.truncate(MAX_ROWS.saturating_sub(reserve));
                    }
                    let room = MAX_ROWS.saturating_sub(rows.len());
                    rows.extend(asset_matches.into_iter().take(room).map(|a| MenuRow::Link {
                        name: a.name,
                        target: LinkTarget::new(dr_model::kind::EntityKind::Asset, a.id),
                        group: entity_links::NameGroup::Asset,
                    }));
                }
                let trimmed = query.trim();
                if !trimmed.is_empty() {
                    let exact = rows.iter().any(|r| {
                        matches!(r, MenuRow::Link { name, .. } if name.eq_ignore_ascii_case(trimmed))
                    });
                    if !exact {
                        rows.push(MenuRow::CreateEntry(trimmed.to_owned()));
                    }
                }
                rows
            }
        }
    }

    fn load_mention_assets(&mut self) -> &[MentionAsset] {
        if self.profile == AssistProfile::Comment {
            return &[];
        }
        if self.mention_assets.is_none() {
            let loaded = self
                .ws
                .as_ref()
                .and_then(|ws| {
                    crate::v3::read(ws, &self.book, |v| {
                        v.assets()
                            .into_iter()
                            .map(|a| MentionAsset {
                                id: a.id.to_string(),
                                pdf: a.kind == dr_model::kind::AssetKind::Pdf,
                                initials: crate::pinyin::Initials::of(&a.name),
                                name: a.name,
                            })
                            .collect::<Vec<_>>()
                    })
                    .ok()
                })
                .unwrap_or_default();
            self.mention_assets = Some(loaded);
        }
        self.mention_assets.as_deref().unwrap_or(&[])
    }

    fn search_mention_assets(&mut self, query: &str) -> Vec<MentionAsset> {
        let q = query.to_lowercase();
        let mut matched: Vec<(bool, MentionAsset)> = self
            .load_mention_assets()
            .iter()
            .filter_map(|a| {
                let contains = a.name.to_lowercase().contains(&q);
                (contains || a.initials.matches(&q)).then(|| (contains, a.clone()))
            })
            .collect();
        matched.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| entity_links::compare_names(&a.1.name, &b.1.name))
        });
        matched.into_iter().map(|(_, a)| a).collect()
    }

    /// Moves the picker's current row by `delta`, wrapping.
    pub fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        if let Some(m) = &mut self.menu {
            let n = m.rows.len() as isize;
            if n > 0 {
                m.selected = ((m.selected as isize + delta).rem_euclid(n)) as usize;
                self.menu_bring = true;
                cx.notify();
            }
        }
    }

    /// Esc: the picker closes and stays closed for this trigger.
    pub fn dismiss(&mut self, cx: &mut Context<Self>) {
        self.close_card();
        self.drop_compose();
        self.material_picker = None;
        if let Some(m) = self.menu.take() {
            self.dismissed = Some((m.chapter, m.at));
        }
        self.hide_bar();
        cx.notify();
    }

    /// Chooses row `ix` of the open picker (the current one when `None`).
    pub fn choose(&mut self, ix: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.menu.take() else { return };
        self.material_picker = None;
        let Some(row) = menu.rows.get(ix.unwrap_or(menu.selected)).cloned() else {
            return;
        };
        let (chapter, at) = (menu.chapter, menu.at);
        let caret = {
            let sel = self.editor.read(cx).selection();
            if sel.chapter != chapter {
                return;
            }
            sel.head
        };
        match row {
            MenuRow::Link { name, target, .. } => {
                self.insert_link(chapter, at..caret, &name, &target, window, cx);
            }
            MenuRow::CreateEntry(name) => {
                self.create_and_insert_link(chapter, at..caret, &name, window, cx);
            }

            MenuRow::Format(format) => {
                self.format_after_slash(chapter, at..caret, format, window, cx);
            }
            MenuRow::Insert(insert) => self.insert(chapter, at..caret, insert, window, cx),
            MenuRow::Action(action) => self.apply_action(chapter, at..caret, action, window, cx),
            MenuRow::Material { id, .. } => {
                let focus = self.editor.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
                cx.emit(AssistEvent::InsertMaterial {
                    chapter,
                    material: id,
                });
            }
            MenuRow::Nothing(_) => {
                let focus = self.editor.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
            }
        }
        self.dismissed = None;
        cx.notify();
    }

    /// Filters the open slash file picker by query text without re-calling `asset.list`.
    pub fn set_material_picker_query(&mut self, query: impl Into<String>, cx: &mut Context<Self>) {
        let q = query.into();
        if let Some(p) = &mut self.material_picker {
            p.query = q.clone();
            p.search.update(cx, |f, cx| {
                if f.text() != q {
                    f.set_text(q, cx);
                }
            });
        }
        self.sync_material_picker_rows(cx);
    }

    /// Filters the open slash file picker by folder (`None` = `全部`) without re-calling `asset.list`.
    pub fn set_material_picker_folder(&mut self, folder: Option<String>, cx: &mut Context<Self>) {
        if let Some(p) = &mut self.material_picker {
            p.folder = folder;
        }
        self.sync_material_picker_rows(cx);
    }

    fn sync_material_picker_rows(&mut self, cx: &mut Context<Self>) {
        let rows = self.filtered_material_rows();
        if let Some(m) = self.menu.as_mut().filter(|m| m.kind == MenuKind::Material) {
            m.rows = rows;
            m.selected = m.selected.min(m.rows.len().saturating_sub(1));
            cx.notify();
        }
    }

    fn filtered_picker_assets(&self) -> Vec<PickerAsset> {
        let Some(p) = &self.material_picker else {
            return Vec::new();
        };
        let subtree: Option<HashSet<String>> = p.folder.as_ref().map(|fid| {
            let mut set = HashSet::new();
            collect_picker_subtree(&p.folders, fid, &mut set);
            set
        });
        let q = p.query.trim().to_lowercase();
        p.assets
            .iter()
            .filter(|a| match &subtree {
                Some(set) => a.folder.as_deref().is_some_and(|f| set.contains(f)),
                None => true,
            })
            .filter(|a| q.is_empty() || a.name.to_lowercase().contains(&q))
            .cloned()
            .collect()
    }

    fn filtered_material_rows(&self) -> Vec<MenuRow> {
        let rows: Vec<MenuRow> = self
            .filtered_picker_assets()
            .into_iter()
            .map(|a| MenuRow::Material {
                id: a.id,
                title: a.name,
                pdf: a.pdf,
            })
            .collect();
        if rows.is_empty() {
            vec![MenuRow::Nothing("还没有文件")]
        } else {
            rows
        }
    }

    fn open_material_picker(
        &mut self,
        chapter: usize,
        at: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ws) = self.ws.as_ref() else {
            return;
        };
        self.material_list_calls += 1;
        let mut raw_assets: Vec<AssetInfo> = ws
            .run::<AssetList>(
                &Actor::User,
                ListIn {
                    book: self.book.clone(),
                    trashed: false,
                },
            )
            .map(|o| o.output)
            .unwrap_or_default();
        raw_assets.sort_by(|a, b| {
            let pa = a.pos.as_deref().and_then(|s| PosKey::parse(s).ok());
            let pb = b.pos.as_deref().and_then(|s| PosKey::parse(s).ok());
            cmp_pos((pa.as_ref(), &a.id), (pb.as_ref(), &b.id))
        });
        let mut raw_folders: Vec<AssetFolderInfo> = ws
            .run::<AssetFolderList>(
                &Actor::User,
                AssetFolderListIn {
                    book: self.book.clone(),
                    trashed: false,
                },
            )
            .map(|o| o.output)
            .unwrap_or_default();
        raw_folders.sort_by(|a, b| {
            let pa = a.pos.as_deref().and_then(|s| PosKey::parse(s).ok());
            let pb = b.pos.as_deref().and_then(|s| PosKey::parse(s).ok());
            cmp_pos((pa.as_ref(), &a.id), (pb.as_ref(), &b.id))
        });
        let store = ws.library();
        let assets: Vec<PickerAsset> = raw_assets
            .into_iter()
            .filter(|a| matches!(a.kind.as_str(), "image" | "pdf"))
            .map(|a| {
                let thumb = store
                    .asset(&a.id, Variant::Thumbnail)
                    .ok()
                    .flatten()
                    .or_else(|| store.asset(&a.id, Variant::Display).ok().flatten())
                    .or_else(|| store.asset(&a.id, Variant::Source).ok().flatten())
                    .and_then(|r| r.path.exists().then_some(r.path));
                PickerAsset {
                    id: a.id,
                    name: a.name,
                    pdf: a.kind == "pdf",
                    folder: a.folder,
                    thumb,
                }
            })
            .collect();

        let strings = crate::file_host::strings(cx);
        let search = cx.new(|cx| {
            TextField::new(
                ElementId::Name("dr-editor-file-pick-search".into()),
                window,
                cx,
            )
            .small()
            .placeholder(strings.find_file)
        });
        let search_sub = cx.subscribe_in(
            &search,
            window,
            |this, field, ev: &FieldEvent, window, cx| match ev {
                FieldEvent::Changed(q) => {
                    if let Some(p) = &mut this.material_picker {
                        p.query = q.clone();
                    }
                    this.sync_material_picker_rows(cx);
                }
                FieldEvent::Submitted(_) => {
                    this.choose(None, window, cx);
                }
                FieldEvent::Cancelled => {
                    if !field.read(cx).text().is_empty() {
                        field.update(cx, |f, cx| f.set_text(String::new(), cx));
                        if let Some(p) = &mut this.material_picker {
                            p.query.clear();
                        }
                        this.sync_material_picker_rows(cx);
                    } else {
                        let focus = this.editor.read(cx).focus_handle(cx);
                        window.focus(&focus, cx);
                        this.dismiss(cx);
                    }
                }
                FieldEvent::Blurred => {}
            },
        );
        let search_focus = search.read(cx).focus_handle(cx);
        self.material_picker = Some(MaterialPickerState {
            search,
            _search_sub: search_sub,
            query: String::new(),
            folder: None,
            assets,
            folders: raw_folders,
        });
        let rows = self.filtered_material_rows();
        self.menu = Some(OpenMenu {
            kind: MenuKind::Material,
            chapter,
            at,
            query: String::new(),
            rows,
            selected: 0,
        });
        self.menu_fresh = true;
        window.focus(&search_focus, cx);
    }

    /// The file picker's 「从电脑选…」: the system's file window, then each
    /// chosen file goes into the library (the same bytes give back the file
    /// already there) and is embedded at the caret, which may by then have
    /// left chapter `chapter`, the menu's ([`AssistEvent::InsertMaterial`],
    /// one per file).
    pub fn pick_material_from_computer(
        &mut self,
        chapter: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        self.material_picker = None;
        let focus = self.editor.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
        let prompt = dr_ui::files::choose(
            PathPromptOptions {
                files: true,
                directories: false,
                multiple: true,
                prompt: None,
            },
            dr_ui::files::PICTURES_AND_PDFS,
            cx,
        );
        let Some(ws) = self.ws.clone() else {
            return;
        };
        let book = self.book.clone();
        let host_fn = crate::file_host::import_paths_fn(cx);
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = prompt.await else {
                return;
            };
            if paths.is_empty() {
                return;
            }
            let imported = cx
                .background_spawn(async move {
                    crate::file_host::import_paths_blocking(host_fn.as_ref(), &ws, &book, &paths)
                })
                .await;
            this.update(cx, |_, cx| {
                let mut flash_keys = Vec::new();
                for file in imported {
                    flash_keys.push(format!("library-asset:{}", file.id));
                    flash_keys.push(file.id.clone());
                    cx.emit(AssistEvent::InsertMaterial {
                        chapter,
                        material: file.id,
                    });
                }
                crate::file_host::trigger_flash(flash_keys, cx);
            })
            .ok();
        })
        .detach();
    }

    /// A format of the slash menu: `/query` goes and the paragraph takes it,
    /// one undo step; one of words is on for what is typed next.
    fn format_after_slash(
        &mut self,
        chapter: usize,
        range: Range<usize>,
        format: Format,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = range.start;
        self.write(chapter, HostStep::Own, window, cx, move |doc| {
            doc.delete(range, ORIGIN_USER);
            if !format.of_words() {
                let ix = doc.line_of(at);
                let back = format.aligns() && format.is_on(doc.line(ix));
                format.put(doc, ix, !back);
            }
            Some(at)
        });
        self.toggle_words(format, window, cx);
    }

    /// Puts a format of words on the selected ones, or takes it off; at a
    /// bare caret, for what is typed next.
    fn toggle_words(&mut self, format: Format, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((key, value)) = format.mark() {
            self.editor
                .update(cx, |e, cx| e.toggle_mark_value(key, value, window, cx));
        }
    }

    /// What the slash menu puts in the text, `/query` gone.
    fn insert(
        &mut self,
        chapter: usize,
        range: Range<usize>,
        insert: Insert,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = range.start;
        self.write(chapter, HostStep::Own, window, cx, move |doc| {
            doc.delete(range, ORIGIN_USER);
            Some(if insert == Insert::Rule {
                put_rule(doc, at)
            } else {
                at
            })
        });
        match insert {
            Insert::Rule => {}
            Insert::Table => cx.emit(AssistEvent::InsertTable { chapter }),
            Insert::File => self.open_material_picker(chapter, at, window, cx),
        }
    }

    fn insert_link(
        &mut self,
        chapter: usize,
        range: Range<usize>,
        name: &str,
        target: &LinkTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = inline::entity_key(&target.id);
        // Picked with @: recorded as manual (`kernel-v5.md` §16).
        let value = entity_links::picked_link_value(target);
        let len = name.chars().count();
        if self.profile == AssistProfile::Comment {
            let text = name.to_owned();
            self.write(chapter, HostStep::Own, window, cx, move |doc| {
                doc.replace(range.clone(), &text, ORIGIN_USER);
                doc.mark(range.start..range.start + len, &key, value, ORIGIN_USER);
                Some(range.start + len)
            });
        } else {
            let text = format!("{name} ");
            self.write(chapter, HostStep::Own, window, cx, move |doc| {
                doc.replace(range.clone(), &text, ORIGIN_USER);
                doc.mark(range.start..range.start + len, &key, value, ORIGIN_USER);
                Some(range.start + len + 1)
            });
        }
    }

    /// Creates a new linkable entry from `@query` and inserts a manual link to it.
    fn create_and_insert_link(
        &mut self,
        chapter: usize,
        range: Range<usize>,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ws) = self.ws.clone() else {
            return;
        };
        // Pick a linkable non-level template from the book without recognizing
        // any built-in template id; prefer a container whose default child
        // template matches it.
        let picked = crate::v3::read(&ws, &self.book, |v| {
            let entries = v.entries_map();
            let templates = v.templates_map();
            let live_templates: Vec<_> = templates
                .values()
                .filter(|t| t.deleted_at.is_none())
                .collect();
            let tpl = live_templates
                .iter()
                .find(|t| t.linkable && !t.level && t.settings.accept != Some(true))
                .or_else(|| live_templates.iter().find(|t| t.linkable && !t.level))
                .or_else(|| live_templates.iter().find(|t| !t.level))
                .or_else(|| live_templates.first())
                .map(|t| t.id.to_string());
            let parent = tpl.as_ref().and_then(|tid| {
                entries
                    .values()
                    .find(|e| {
                        e.deleted_at.is_none()
                            && e.level
                            && dr_model::v3::resolve_level_settings(
                                Some(&e.id),
                                &entries,
                                &templates,
                            )
                            .default_template
                            .as_ref()
                            .is_some_and(|c| c.as_str() == tid)
                    })
                    .map(|e| e.id.to_string())
            });
            (tpl, parent)
        })
        .ok();
        let (template, parent) = match picked {
            Some((Some(t), p)) => (t, p),
            _ => return,
        };
        let mut payload = serde_json::json!({
            "book": self.book,
            "template": template,
            "title": name,
        });
        if let Some(p) = parent {
            payload["parent"] = serde_json::Value::String(p);
        }
        let Ok(out) = crate::v3::call(&ws, "entry.create", payload) else {
            return;
        };
        let Some(id) = out["id"].as_str() else {
            return;
        };
        let target = LinkTarget::new(dr_model::kind::EntityKind::Entry, id);
        self.invalidate_names(cx);
        self.insert_link(chapter, range, name, &target, window, cx);
    }

    /// Drifting's own slash entries: `/query` goes, then the action.
    fn apply_action(
        &mut self,
        chapter: usize,
        range: Range<usize>,
        action: SlashAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            SlashAction::Mention => {
                self.write(chapter, HostStep::Own, window, cx, |doc| {
                    doc.replace(range.clone(), "@", ORIGIN_USER);
                    Some(range.start + 1)
                });
                // Written as the assist's own edit: open the @ picker here.
                self.update_menu(cx);
            }
            SlashAction::Todo => {
                self.write(chapter, HostStep::Own, window, cx, |doc| {
                    doc.delete(range.clone(), ORIGIN_USER);
                    let ix = doc.line_of(range.start);
                    let start = doc.line_start(ix);
                    if crate::todo::parse(&doc.line(ix).text).is_some() {
                        return Some(range.start);
                    }
                    doc.replace(start..start, TODO_MARKER, ORIGIN_USER);
                    Some(range.start + TODO_MARKER.chars().count())
                });
            }
            SlashAction::Comment => {
                let mut paragraph = range.start..range.start;
                self.write(chapter, HostStep::Own, window, cx, |doc| {
                    doc.delete(range.clone(), ORIGIN_USER);
                    let ix = doc.line_of(range.start);
                    let start = doc.line_start(ix);
                    paragraph = start..start + doc.line(ix).chars;
                    Some(range.start)
                });
                cx.emit(AssistEvent::Comment {
                    chapter,
                    range: paragraph,
                });
            }
            SlashAction::PositionLink => {
                let mut line = 0;
                self.write(chapter, HostStep::Own, window, cx, |doc| {
                    doc.delete(range.clone(), ORIGIN_USER);
                    line = doc.line_of(range.start);
                    Some(range.start)
                });
                if let Some(link) = self.position_link(chapter, line) {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(link.clone()));
                    cx.emit(AssistEvent::LinkCopied { chapter, link });
                }
            }
        }
    }

    /// The location link of paragraph `line` of chapter `chapter`, in the
    /// document form: `drifting:<group>/id-<id>/prose.md#L<2N+1>`.
    pub fn position_link(&self, chapter: usize, line: usize) -> Option<String> {
        if let Some((entry, module)) = self.docs.get(chapter).and_then(|d| crate::v3::body(d)) {
            return Some(
                crate::v3_link::Address {
                    book: None,
                    endpoint: crate::v3_link::Endpoint::Entry {
                        id: dr_model::id::EntryId::parse(&entry).ok()?,
                        module: Some(dr_model::id::ModuleId::parse(&module).ok()?),
                    },
                    lines: Some((
                        (line as u32).saturating_mul(2).saturating_add(1),
                        (line as u32).saturating_mul(2).saturating_add(1),
                    )),
                }
                .format("drifting-next-dev"),
            );
        }

        None
    }

    // ----- selection bar ------------------------------------------------------------

    // ----- the link card -------------------------------------------------------------

    /// The link card that is open: the link's chapter and its target.
    pub fn card(&self) -> Option<(usize, &LinkTarget)> {
        self.card.as_ref().map(|c| (c.chapter, &c.facts.target))
    }

    fn close_card(&mut self) {
        self.card = None;
        self.card_task = None;
        self.over_card = false;
        self.relate.card_closed();
    }

    fn on_decoration(
        &mut self,
        event: &DecorationEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let DecorationEvent::Pointed { ids } = event else {
            return;
        };
        // A finger taps a name; nothing rests on one ([`phone`]).
        if dr_ui::touch::is_phone(cx) {
            return;
        }
        // While a relation is being made or link interaction is off, a name is not carded.
        if self.relate.composing() || !self.entity_link_interactive {
            if self.pointed_link.take().is_some() {
                self.editor
                    .update(cx, |e, cx| e.set_pointer_cursor(false, cx));
            }
            return;
        }
        let link = ids
            .iter()
            .find(|(_, k)| k.group == "links")
            .map(|(c, k)| (*c, k.id.clone()));
        if link == self.pointed_link {
            return;
        }
        self.pointed_link = link.clone();
        let pointing = link
            .as_ref()
            .is_some_and(|(chapter, id)| self.link_target(*chapter, id, cx).is_some());
        self.editor
            .update(cx, |e, cx| e.set_pointer_cursor(pointing, cx));
        let wait = dr_ui::tokens::motion::dwell::HOVER_CARD_DELAY;
        match link {
            Some((chapter, id)) => {
                // Rest on it a moment, then open (another link's card goes).
                if self
                    .card
                    .as_ref()
                    .is_some_and(|c| c.chapter != chapter || c.id != id)
                {
                    self.close_card();
                }
                if self.card.is_none() {
                    self.card_task = Some(cx.spawn_in(window, async move |this, cx| {
                        cx.background_executor().timer(wait).await;
                        this.update(cx, |this, cx| this.open_card(chapter, id, cx))
                            .ok();
                    }));
                }
            }
            None if self.card.is_some() => {
                // A moment to reach the card.
                let grace = dr_ui::tokens::motion::dwell::HOVER_CARD_GRACE;
                self.card_task = Some(cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(grace).await;
                    this.update(cx, |this, cx| {
                        if !this.over_card && this.pointed_link.is_none() {
                            this.close_card();
                            cx.notify();
                        }
                    })
                    .ok();
                }));
            }
            None => self.card_task = None,
        }
    }

    /// The target of link decoration `id` in chapter `chapter`.
    fn link_target(&self, chapter: usize, id: &str, cx: &App) -> Option<LinkTarget> {
        let link = self.painted_link(chapter, id, cx)?;
        Some(LinkTarget::new(link.kind, link.target))
    }

    /// The link the decoration `id` is painted for, as the text has it.
    fn painted_link(
        &self,
        chapter: usize,
        id: &str,
        cx: &App,
    ) -> Option<dr_model::v3::EntityLinkV3> {
        let e = self.editor.read(cx);
        let range = e.decoration_range(chapter, "links", id)?;
        let doc = &e.book().chapters.get(chapter)?.doc;
        let marks = doc.marks_before(range.start + 1);
        // The first mark there that reads as a link (`kernel-v5.md` §16).
        marks.entities().find_map(|(target, value)| {
            dr_doc::prose::v3::decode_entity_link(target, value)
                .filter(|link| self.shows_as_link(link, value))
        })
    }

    /// Whether `link` (its raw `value`) reads as a link now: through the
    /// editor's extension when it has one, from the book otherwise.
    fn shows_as_link(&self, link: &dr_model::v3::EntityLinkV3, value: &loro::LoroValue) -> bool {
        match &self.extension {
            Some(x) => x.show(&link.kind, &link.target, value).is_link(),
            None => self
                .ws
                .as_ref()
                .is_some_and(|ws| crate::v3::link_show(ws, &self.book, link).is_link()),
        }
    }

    fn open_card(&mut self, chapter: usize, id: SharedString, cx: &mut Context<Self>) {
        self.card_task = None;
        if self.pointed_link.as_ref() == Some(&(chapter, id.clone())) {
            self.show_card(chapter, id, cx);
        }
    }

    /// Opens the card of link `id`; whether it has one.
    fn show_card(&mut self, chapter: usize, id: SharedString, cx: &mut Context<Self>) -> bool {
        let Some(ws) = self.ws.as_ref() else {
            return false;
        };
        let Some(target) = self.link_target(chapter, &id, cx) else {
            return false;
        };
        let Some(facts) = crate::link_card::card_facts(ws, &self.book, &target) else {
            return false;
        };
        self.card = Some(OpenCard { chapter, id, facts });
        cx.notify();
        true
    }

    /// A plain click on a live link: the host opens its target. Returns whether
    /// an entity link was handled.
    pub fn link_clicked(&mut self, cx: &mut Context<Self>) -> bool {
        if self.relate.composing() || !self.entity_link_interactive {
            return false;
        }
        let Some((chapter, id)) = self.pointed_link.clone() else {
            return false;
        };
        let link = self.painted_link(chapter, &id, cx);
        self.close_card();
        let Some(link) = link else {
            return false;
        };
        self.open_entity_link_v3(link, cx);
        true
    }

    /// Opens an external `http://` or `https://` URL link under the caret, if any.
    pub fn url_link_clicked(&mut self, cx: &mut Context<Self>) -> bool {
        let url = self.editor.update(cx, |e, _| {
            let sel = e.selection();
            if !sel.is_empty() {
                return None;
            }
            let doc = &e.book().chapters.get(sel.chapter)?.doc;
            let max = doc.max_cursor();
            let candidate = if sel.head < max {
                doc.marks_before(sel.head + 1).link().map(str::to_owned)
            } else {
                None
            }
            .or_else(|| {
                (sel.head > 0)
                    .then(|| doc.marks_before(sel.head).link().map(str::to_owned))
                    .flatten()
            });
            candidate.filter(|u| u.starts_with("https://") || u.starts_with("http://"))
        });
        if let Some(url) = url {
            cx.open_url(&url);
            return true;
        }
        false
    }

    /// Body and table clicks share the versioned endpoint and raw mark reader.
    /// Whether there was something to open.
    pub fn open_entity_link_v3(
        &mut self,
        link: dr_model::v3::EntityLinkV3,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(ws) = self.ws.as_ref().filter(|_| self.entity_link_interactive) else {
            return false;
        };
        // An automatic link whose entry's 「自动链接」 is off (or any while
        // the setting is off) reads as text and opens nothing
        // (`kernel-v5.md` §16); so does a trashed file's.
        crate::v3::link_show(ws, &self.book, &link).is_link()
            && crate::link_card::card_facts(
                ws,
                &self.book,
                &LinkTarget::new(link.kind.clone(), link.target.clone()),
            )
            .is_some()
            && crate::links::open_v3(ws, &self.book, link, cx)
    }

    fn hide_bar(&mut self) {
        self.bar = None;
        self.bar_task = None;
        self.bar_at = BarAt::default();
    }

    /// Whether the bar shows for what is still selected: a format changes
    /// how the words look and not which they are, by the bar or by its key,
    /// and the bar stays (the author, 2026-12-27: 「那个样式浮层会短暂消失
    /// 一下再出现。能不能避免它消失？」).
    fn bar_stands(&self, cx: &App) -> bool {
        self.bar.is_some() && self.bar_for == Some(selected(&self.editor.read(cx).selection()))
    }

    /// The bar keeps its place while a format is put on under it: the words
    /// grow or move, the button just pressed does not.
    fn hold_bar(&mut self, cx: &mut Context<Self>) {
        if self.bar_at.drawn.is_none() {
            return;
        }
        self.bar_at.held = true;
        let this = cx.entity();
        self.editor.update(cx, |e, _| {
            // The editor is still at work when it calls.
            e.after_next_paint(move |_, cx| {
                cx.defer(move |cx| this.update(cx, |a, cx| a.settle_bar(cx)))
            })
        });
    }

    /// The words are drawn as they are now: the bar stays where it was as
    /// long as it is beside them and covers none of them.
    fn settle_bar(&mut self, cx: &mut Context<Self>) {
        self.bar_at.held = false;
        self.bar_at.off = Point::default();
        if let Some((chapter, range)) = self.bar.clone()
            && let Some(was) = self.bar_at.drawn
            && let Some(words) = self.editor.read(cx).range_bounds(chapter, range)
        {
            let size = self.bar_size();
            let own = self.bar_place(words);
            let beside = was.x < words.right() && was.x + size.width > words.left();
            let above = own.y < words.top();
            let clear = if above {
                was.y + size.height <= words.top()
            } else {
                was.y >= words.bottom()
            };
            let near = (was.y - own.y).abs() <= px(BAR_STAYS);
            if beside && clear && near {
                self.bar_at.off = was - own;
            }
        }
        cx.notify();
    }

    fn schedule_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hide_bar();
        let sel = self.editor.read(cx).selection();
        // A phone's row has the bar's buttons ([`phone`]).
        if sel.is_empty() || dr_ui::touch::is_phone(cx) {
            cx.notify();
            return;
        }
        self.bar_task = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(BAR_DELAY).await;
                let again = this
                    .update_in(cx, |this, window, cx| this.show_bar(window, cx))
                    .unwrap_or(false);
                if !again {
                    break;
                }
            }
        }));
        cx.notify();
    }

    /// Shows the bar if the selection settled; true to look again later (the
    /// mouse is still down).
    fn show_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let e = self.editor.read(cx);
        if e.is_selecting() {
            return true;
        }
        let sel = e.selection();
        if sel.is_empty() || e.composition().is_some() {
            return false;
        }
        let focused = gpui::Focusable::focus_handle(e, cx).is_focused(window);
        let across = sel.spans_chapters();
        let (chapter, range, words) = if across {
            // Over the caret's chapter's part, or the anchor's when the
            // caret's holds none of it (it sits at that chapter's start).
            let part = |c: usize| e.selected_in(c).filter(|(r, _)| !r.is_empty());
            let (chapter, range) = match part(sel.chapter) {
                Some((r, _)) => (sel.chapter, r),
                None => match part(sel.anchor_chapter) {
                    Some((r, _)) => (sel.anchor_chapter, r),
                    None => return false,
                },
            };
            (chapter, range, !e.selected_text().trim().is_empty())
        } else {
            let doc = &e.book().chapters[sel.chapter].doc;
            let words = !doc.slice(sel.range()).trim().is_empty();
            (sel.chapter, sel.range(), words)
        };
        if focused && words {
            self.bar = Some((chapter, range));
            self.bar_for = Some(selected(&sel));
            self.bar_at = BarAt::default();
            self.bar_across = across;
            self.bar_task = None;
            cx.notify();
        }
        false
    }

    /// Puts `format` on what is selected (at a bare caret, on the paragraph
    /// and on what is typed next), or takes it off where all of it has it.
    /// The selection stands, and with it the bar.
    pub fn format(&mut self, format: Format, window: &mut Window, cx: &mut Context<Self>) {
        if format.of_words() {
            self.toggle_words(format, window, cx);
            return;
        }
        let sel = self.editor.read(cx).selection();
        let on = self.active(&[format], cx)[0];
        if format == Format::Body || (sel.spans_chapters() && format.heading().is_some()) {
            let kind = format.heading().unwrap_or(BlockKind::Body);
            self.editor
                .update(cx, |e, cx| e.set_paragraphs(kind, window, cx));
        } else if !sel.spans_chapters() {
            self.write(sel.chapter, HostStep::Own, window, cx, move |doc| {
                for ix in lines_of(doc, &sel.range()) {
                    format.put(doc, ix, !on);
                }
                None
            });
        }
    }

    /// Which of `formats` all that is selected has; at a bare caret, the
    /// paragraph, and what is typed there.
    fn active(&self, formats: &[Format], cx: &mut Context<Self>) -> Vec<bool> {
        self.editor.update(cx, |e, _| {
            let sel = e.selection();
            let parts = if sel.spans_chapters() {
                e.book().split_range(sel.book_range())
            } else {
                vec![(sel.chapter, sel.range())]
            };
            formats
                .iter()
                .map(|format| {
                    if let Some((key, _)) = format.mark() {
                        return e.mark_active(key);
                    }
                    let mut lines = parts.iter().flat_map(|(chapter, range)| {
                        let doc = &e.book().chapters[*chapter].doc;
                        lines_of(doc, range).map(|ix| format.is_on(doc.line(ix)))
                    });
                    lines
                        .next()
                        .is_some_and(|first| first && lines.all(|on| on))
                })
                .collect()
        })
    }

    /// The bar's 添加批注.
    pub fn bar_comment(&mut self, cx: &mut Context<Self>) {
        // A comment is on one document: not on a selection across chapters.
        if self.bar_across {
            return;
        }
        let bar = self.bar.take();
        self.hide_bar();
        if let Some((chapter, range)) = bar {
            cx.emit(AssistEvent::Comment { chapter, range });
        }
        cx.notify();
    }

    // ----- drawing ------------------------------------------------------------------

    fn menu_element(&self, menu: &OpenMenu, window: &Window, cx: &mut Context<Self>) -> Menu {
        use entity_links::NameGroup;
        let this = cx.entity();
        let theme = Theme::of(window, cx);
        let mut list = Menu::new("dr-editor-picker").width(MenuWidth::Wide);
        let mut section: Option<NameGroup> = None;
        let strings = crate::file_host::strings(cx);
        for (ix, row) in menu.rows.iter().enumerate() {
            // Each group under its heading; 创建条目 after a hairline.
            match row {
                MenuRow::Link { group, .. } if section != Some(*group) => {
                    if section.is_some() {
                        list = list.separator(&theme);
                    }
                    let label = if *group == NameGroup::Entry {
                        self.entry_label.clone().unwrap_or_default()
                    } else {
                        group.label().into()
                    };
                    if !label.is_empty() {
                        list = list.section(label, &theme);
                    }
                    section = Some(*group);
                }
                MenuRow::CreateEntry(_) if ix > 0 => {
                    list = list.separator(&theme);
                }

                _ if ix > 0
                    && row.slash_group().is_some()
                    && row.slash_group() != menu.rows[ix - 1].slash_group() =>
                {
                    list = list.separator(&theme);
                }
                _ => {}
            }
            let (icon, label, trailing): (RowIcon, SharedString, Option<&str>) = match row {
                MenuRow::Link {
                    name,
                    target,
                    group,
                } => {
                    if *group == NameGroup::Asset {
                        let is_pdf = self
                            .mention_assets
                            .as_ref()
                            .and_then(|list| list.iter().find(|a| a.id == target.id))
                            .is_some_and(|a| a.pdf);
                        (
                            if is_pdf { Icon::FileText } else { Icon::Image }.into(),
                            name.clone().into(),
                            if is_pdf { Some("PDF") } else { None },
                        )
                    } else {
                        let kind = match group {
                            NameGroup::Element => sand::Kind::Element,
                            NameGroup::Chapter => sand::Kind::Chapter(0),
                            NameGroup::Idea => sand::Kind::Drift { loose: false },
                            NameGroup::Entry | NameGroup::Asset | NameGroup::Other => {
                                sand::Kind::Category
                            }
                        };
                        (RowIcon::Mark(kind, None), name.clone().into(), None)
                    }
                }
                MenuRow::CreateEntry(name) => (
                    Icon::Plus.into(),
                    format!(
                        "{}{name}{}",
                        strings.mention_create_entry_prefix, strings.mention_create_entry_suffix
                    )
                    .into(),
                    None,
                ),

                MenuRow::Format(_) | MenuRow::Insert(_) | MenuRow::Action(_) => {
                    let (icon, label, _) = row.of_slash(&strings).expect("a slash menu row");
                    (icon.into(), label, None)
                }
                MenuRow::Material { title, pdf, .. } => (
                    if *pdf { Icon::FileText } else { Icon::Image }.into(),
                    title.clone().into(),
                    Some(if *pdf { "PDF" } else { "" }),
                ),
                MenuRow::Nothing(_) => (Icon::ImagePlus.into(), strings.empty.clone(), None),
            };
            let this = this.clone();
            let mut item = MenuItem::new(("dr-editor-picker-row", ix), icon, label)
                .current(ix == menu.selected)
                .on_click(move |_, window, cx| {
                    this.update(cx, |a, cx| a.choose(Some(ix), window, cx));
                });
            if let Some(word) = trailing.filter(|w| !w.is_empty()) {
                item = item.trailing(word);
            }
            list = list.item(item);
        }
        list
    }

    fn material_picker_element(
        &self,
        menu: &OpenMenu,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(picker) = &self.material_picker else {
            return div().into_any_element();
        };
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let strings = crate::file_host::strings(cx);
        let all_count = picker.assets.len();
        let all_selected = picker.folder.is_none();
        let mut chips = div().flex().flex_row().flex_wrap().gap(px(4.));
        chips = chips.child(
            div()
                .id("dr-editor-file-pick-chip-all")
                .px(px(8.))
                .py(px(2.))
                .rounded_full()
                .cursor_pointer()
                .role(gpui::Role::Button)
                .bg(if all_selected {
                    p.wash_accent_strong()
                } else {
                    p.wash_subtle()
                })
                .font_role(Role::Index)
                .type_px(s.caption, s.line_caption)
                .text_color(if all_selected {
                    p.ink(1).solid()
                } else {
                    p.ink(3).solid()
                })
                .child(format!("{} {all_count}", strings.all_folders))
                .on_click(cx.listener(|a, _, _, cx| a.set_material_picker_folder(None, cx))),
        );
        for folder in &picker.folders {
            let mut set = HashSet::new();
            collect_picker_subtree(&picker.folders, &folder.id, &mut set);
            let count = picker
                .assets
                .iter()
                .filter(|a| a.folder.as_deref().is_some_and(|f| set.contains(f)))
                .count();
            let selected = picker.folder.as_deref() == Some(folder.id.as_str());
            let fid = folder.id.clone();
            chips = chips.child(
                div()
                    .id(ElementId::Name(
                        format!("dr-editor-file-pick-chip-{}", folder.id).into(),
                    ))
                    .px(px(8.))
                    .py(px(2.))
                    .rounded_full()
                    .cursor_pointer()
                    .role(gpui::Role::Button)
                    .bg(if selected {
                        p.wash_accent_strong()
                    } else {
                        p.wash_subtle()
                    })
                    .font_role(Role::Index)
                    .type_px(s.caption, s.line_caption)
                    .text_color(if selected {
                        p.ink(1).solid()
                    } else {
                        p.ink(3).solid()
                    })
                    .child(format!("{} {count}", folder.name))
                    .on_click(cx.listener(move |a, _, _, cx| {
                        a.set_material_picker_folder(Some(fid.clone()), cx);
                    })),
            );
        }

        let shown = self.filtered_picker_assets();
        let mut grid = scroll_y("dr-editor-file-pick-grid")
            .max_h(px(248.))
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(6.));
        if shown.is_empty() {
            grid = grid.child(
                div()
                    .w_full()
                    .py(px(18.))
                    .flex()
                    .justify_center()
                    .font_role(Role::Ui)
                    .type_px(s.secondary, s.line_body)
                    .text_color(p.ink(4).solid())
                    .child(strings.empty),
            );
        } else {
            for (ix, asset) in shown.into_iter().enumerate() {
                let is_current = ix == menu.selected;
                grid = grid.child(
                    div()
                        .id(ElementId::Name(
                            format!("dr-editor-file-pick-cell-{}", asset.id).into(),
                        ))
                        .w(px(100.))
                        .p(px(4.))
                        .rounded(px(radius::SM))
                        .cursor_pointer()
                        .role(gpui::Role::Button)
                        .aria_label(asset.name.clone())
                        .when(is_current, |d| {
                            d.bg(p.wash_accent())
                                .border(px(surface::HAIRLINE))
                                .border_color(p.accent.alpha(0.45))
                        })
                        .hover(move |st| st.bg(p.wash_hover()))
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .child(
                            div()
                                .w_full()
                                .h(px(70.))
                                .rounded(px(radius::MENU_ROW))
                                .overflow_hidden()
                                .bg(p.wash_subtle())
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(match asset.thumb {
                                    Some(path) => img(path)
                                        .size_full()
                                        .object_fit(if asset.pdf {
                                            ObjectFit::Contain
                                        } else {
                                            ObjectFit::Cover
                                        })
                                        .into_any_element(),
                                    None => sand::icon(
                                        if asset.pdf {
                                            Icon::FileText
                                        } else {
                                            Icon::Image
                                        },
                                        18.,
                                        p.ink(3).solid(),
                                    )
                                    .into_any_element(),
                                }),
                        )
                        .child(
                            div()
                                .w_full()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .font_role(Role::Ui)
                                .type_px(s.caption, s.line_caption)
                                .text_color(p.ink(2).solid())
                                .child(asset.name),
                        )
                        .on_click(cx.listener(move |a, _, window, cx| {
                            a.choose(Some(ix), window, cx);
                        })),
                );
            }
        }

        let chapter = menu.chapter;
        paper::flat_surface(
            p.desk,
            div()
                .id("dr-editor-file-picker")
                .relative()
                .occlude()
                .w(px(340.))
                .p(px(10.))
                .rounded(px(radius::SHEET))
                .shadow(float_shadow(p))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(slab_edge(p, radius::SHEET))
                .on_mouse_down_out(cx.listener(|a, _, _, cx| a.dismiss(cx)))
                .child(picker.search.clone())
                .child(chips)
                .child(grid)
                .child(div().h(px(1.)).w_full().bg(p.hairline()))
                .child(
                    div()
                        .id("dr-editor-file-pick-from-disk")
                        .px(px(8.))
                        .py(px(5.))
                        .rounded(px(radius::MENU_ROW))
                        .cursor_pointer()
                        .role(gpui::Role::MenuItem)
                        .hover(move |st| st.bg(p.wash_hover()))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .font_role(Role::Index)
                        .type_px(s.secondary, s.line_body)
                        .text_color(p.ink(2).solid())
                        .weight(weight::MEDIUM)
                        .child(sand::icon(Icon::ImagePlus, 14., p.ink(2).solid()))
                        .child(strings.pick_from_computer)
                        .on_click(cx.listener(move |a, _, window, cx| {
                            a.pick_material_from_computer(chapter, window, cx);
                        })),
                ),
        )
        .into_any_element()
    }

    /// Two rows: what a paragraph can be, then what words can be with 批注 at
    /// its end, nearest the words.
    fn bar_element(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Theme::of(window, cx).palette;
        let strings = crate::file_host::strings(cx);
        let this = cx.entity();
        let across = self.bar_across;
        let paragraphs: Vec<Vec<Format>> = Format::paragraphs(self.profile).collect();
        let all: Vec<Format> = paragraphs.iter().flatten().copied().collect();
        let on: HashMap<Format, bool> = [&all[..], &Format::WORDS]
            .concat()
            .into_iter()
            .zip(self.active(&[&all[..], &Format::WORDS].concat(), cx))
            .collect();
        let button = |format: Format| {
            let this = this.clone();
            // One document's paragraphs at a time, but for the headings and
            // 正文, which have commands of their own.
            let one = !format.of_words() && format != Format::Body && format.heading().is_none();
            IconButton::new(
                ElementId::Name(format!("dr-editor-bar-{}", format.id()).into()),
                format.icon(),
            )
            .label(format.label(&strings))
            .when_some(format.shortcut(), |b, key| b.shortcut(key))
            .in_tray()
            .selected(on[&format])
            .disabled(across && one)
            .on_click(move |_, window, cx| this.update(cx, |a, cx| a.format(format, window, cx)))
        };
        let row = || div().flex().flex_row().items_center();
        let mut of_paragraph = row();
        for (ix, group) in paragraphs.iter().enumerate() {
            if ix > 0 {
                of_paragraph = of_paragraph.child(
                    div()
                        .w(px(0.5))
                        .h(px(18.))
                        .mx(px((BAR_LINE - 0.5) / 2.))
                        .bg(p.hairline()),
                );
            }
            of_paragraph = of_paragraph.children(group.iter().map(|f| button(*f)));
        }
        // A comment is on one entry's words.
        let comment = (self.profile == AssistProfile::Full && !across).then(|| {
            let comment = this.clone();
            IconButton::new("dr-editor-bar-comment", Icon::CommentPlus)
                .label(strings.bar_add_comment.clone())
                .in_tray()
                .on_click(move |_, _, cx| comment.update(cx, |a, cx| a.bar_comment(cx)))
        });
        let of_words = row()
            .children(Format::WORDS.map(button))
            .child(div().flex_1())
            .children(comment);
        dr_ui::glass::surface(
            dr_ui::glass::Ground::flat(p.desk),
            div()
                .id("dr-editor-bar")
                .debug_selector(|| "dr-editor-bar".into())
                .relative()
                .rounded(px(dr_ui::tokens::radius::SHEET))
                .shadow(dr_ui::components::menu::float_shadow(p))
                .occlude()
                .child(dr_ui::components::menu::slab_edge(
                    p,
                    dr_ui::tokens::radius::SHEET,
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .p(px(BAR_PAD))
                        .child(of_paragraph)
                        .child(of_words),
                ),
        )
    }

    /// How large the bar is (its buttons are a fixed size).
    fn bar_size(&self) -> gpui::Size<Pixels> {
        let groups: Vec<_> = Format::paragraphs(self.profile).collect();
        let paragraphs = groups.iter().map(Vec::len).sum::<usize>() as f32 * BAR_BUTTON
            + (groups.len() - 1) as f32 * BAR_LINE;
        let comment = usize::from(self.profile == AssistProfile::Full);
        let words = (Format::WORDS.len() + comment) as f32 * BAR_BUTTON;
        size(
            px(paragraphs.max(words) + 2. * BAR_PAD),
            px(2. * BAR_BUTTON + 2. * BAR_PAD),
        )
    }

    /// Where the bar goes: centred 8 px above the selection, below it when
    /// there is no room above (and kept inside the window by the overlay).
    fn bar_place(&self, sel: Bounds<Pixels>) -> Point<Pixels> {
        let bar = self.bar_size();
        let x = sel.center().x - bar.width / 2.;
        let above = sel.top() - px(BAR_GAP) - bar.height;
        let y = if above >= px(dr_ui::components::overlay::MARGIN) {
            above
        } else {
            sel.bottom() + px(BAR_GAP)
        };
        point(x, y)
    }
}

impl Render for Assist {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let origin_cell = self.assist_origin.clone();
        let mut root = div().absolute().top_0().left_0().size_0().child(
            canvas(
                move |bounds, _, _| origin_cell.set(bounds.origin),
                |_, _, _, _| {},
            )
            .size_0(),
        );
        if let Some(ext) = &self.extension {
            let origin = self.assist_origin.get();
            let e = self.editor.read(cx);
            let link_color = e.style().link.opacity(0.85);
            for chapter in 0..self.docs.len() {
                for (id, is_pdf) in ext.file_link_badges(chapter) {
                    if let Some(painted) = e.painted_decoration(chapter, "links", &id)
                        && let Some(last_box) = painted.boxes.last().copied()
                    {
                        let left = last_box.right() - origin.x + px(1.5);
                        let top = last_box.center().y - origin.y - px(5.5);
                        root = root.child(
                            div()
                                .debug_selector(|| "dr-editor-file-link-badge".into())
                                .absolute()
                                .left(left)
                                .top(top)
                                .child(sand::icon(
                                    if is_pdf { Icon::FileText } else { Icon::Image },
                                    11.,
                                    link_color,
                                )),
                        );
                    }
                }
            }
        }
        let focused = {
            let e = self.editor.read(cx);
            gpui::Focusable::focus_handle(e, cx).is_focused(window)
        };
        if let Some(menu) = self
            .menu
            .clone()
            .filter(|m| focused || m.kind == MenuKind::Material)
        {
            let e = self.editor.read(cx);
            let anchor = e
                .range_bounds(menu.chapter, menu.at..menu.at + 1)
                .or_else(|| e.caret_bounds());
            if let Some(rect) = anchor {
                // A phone's list stays clear of the keyboard, on the side of
                // the line that has more room.
                let phone = room_by(rect, window, cx);
                let (align, gap) = (Align::Start, 2.);
                let place = match phone {
                    Some((true, _)) => Place::Above { rect, align, gap },
                    _ => Place::Rect { rect, align, gap },
                };
                let popup = if menu.kind == MenuKind::Material {
                    self.material_picker_element(&menu, window, cx)
                } else {
                    let list = self.menu_element(&menu, window, cx);
                    let most = phone.map_or(MENU_MOST, |(_, most)| most);
                    let bring = std::mem::take(&mut self.menu_bring);
                    list.at_most(most)
                        .scrolled_by(&self.menu_scroll, bring)
                        .into_any_element()
                };
                root = root.child(dr_ui::components::float(place, Layer::Popover, popup));
            }
            // The trigger was just typed: place the menu again once the
            // editor has drawn it.
            if std::mem::take(&mut self.menu_fresh) {
                let this = cx.entity();
                self.editor.update(cx, |e, _| {
                    e.after_next_paint(move |_, cx| {
                        this.update(cx, |_, cx| cx.notify());
                    })
                });
            }
        }
        let phone = dr_ui::touch::is_phone(cx);
        self.editor.update(cx, |e, cx| e.set_touch(phone, cx));
        if phone {
            return root.children(self.phone_card(window, cx));
        }
        // The relation lines under the card, and the relation composer.
        if self.profile != AssistProfile::Comment {
            root = self.relation_overlay(root, window, cx);
        }
        if let Some(card) = self.card.clone() {
            let painted = self
                .editor
                .read(cx)
                .painted_decoration(card.chapter, "links", &card.id);
            if let Some(rect) =
                painted.and_then(|p| p.boxes.iter().copied().reduce(|a, b| a.union(&b)))
            {
                // Away from the lines: above the name when more go down.
                let above = self.card_goes_above();
                let this = cx.entity();
                let (actions, danger_actions) =
                    if card.facts.target.kind == dr_model::kind::EntityKind::Entry {
                        let start = cx.entity();
                        let switch = cx.entity();
                        let on = card.facts.auto_link;
                        let entry = card.facts.target.id.clone();
                        let (mut extra_normal, extra_danger) =
                            crate::link_card::extra_entry_actions(&entry, window, cx);
                        let mut rows = vec![
                            dr_ui::components::CardAction::new(
                                "dr-editor-link-card-relate",
                                Icon::KnotLinks,
                                self.relate_label(),
                            )
                            .on_click(move |_, window, cx| {
                                start.update(cx, |a, cx| a.start_relation(window, cx));
                            })
                            .into_any_element(),
                            // The entry's own 「自动链接」 under 「建关系」
                            // (`kernel-v5.md` §16): off, this link and every
                            // automatic one to the entry read as text.
                            dr_ui::components::CardAction::new(
                                "dr-editor-link-card-auto-link",
                                Icon::Hook,
                                self.auto_link_label(),
                            )
                            .current(on)
                            .on_click(move |_, _, cx| {
                                let entry = entry.clone();
                                switch.update(cx, |a, cx| {
                                    // Shown at once; turned off, the card goes
                                    // with the link once the editor redraws.
                                    if let Some(card) = a.card.as_mut() {
                                        card.facts.auto_link = !on;
                                    }
                                    cx.emit(AssistEvent::AutoLink { entry, on: !on });
                                    cx.notify();
                                });
                            })
                            .into_any_element(),
                        ];
                        rows.append(&mut extra_normal);
                        (rows, extra_danger)
                    } else {
                        (Vec::new(), Vec::new())
                    };
                let body = div()
                    .id("dr-editor-link-card")
                    .debug_selector(|| "dr-editor-link-card".into())
                    .occlude()
                    .on_hover(move |on, _, cx| {
                        let on = *on;
                        this.update(cx, |a, cx| {
                            a.over_card = on;
                            if !on && a.pointed_link.is_none() {
                                a.close_card();
                                cx.notify();
                            }
                        });
                    })
                    .child(crate::link_card::card_element_with_sections(
                        &card.facts,
                        actions,
                        danger_actions,
                        window,
                        cx,
                    ));
                let place = if above {
                    Place::Above {
                        rect,
                        align: Align::Start,
                        gap: 8.,
                    }
                } else {
                    Place::below(rect, 8.)
                };
                root = root.child(dr_ui::components::float(place, Layer::Popover, body));
            }
        }
        if let Some((chapter, range)) = self.bar.clone().filter(|_| focused) {
            let rect = self.editor.read(cx).range_bounds(chapter, range);
            if let Some(rect) = rect {
                let at = match self.bar_at.drawn {
                    Some(at) if self.bar_at.held => at,
                    _ => self.bar_place(rect) + self.bar_at.off,
                };
                self.bar_at.drawn = Some(at);
                let bar = self.bar_element(window, cx);
                root = root.child(dr_ui::components::float(
                    Place::Point(at),
                    Layer::Popover,
                    bar,
                ));
            }
        }
        root
    }
}

/// The view's editor element with the assist around it: its overlay beside
/// the editor, and ↑ ↓ Enter Esc going to the open picker first.
pub fn wrap(assist: &Entity<Assist>, editor: impl IntoElement) -> impl IntoElement {
    wrap_at(assist, editor, false, false)
}

/// Module pages sit in a scrolling composition. Read the preceding frame's
/// text geometry before the accessibility-enabled editor clears it for paint.
/// The assist's deferred overlays still paint above the text.
pub fn wrap_module(assist: &Entity<Assist>, editor: impl IntoElement) -> impl IntoElement {
    wrap_at(assist, editor, true, false)
}

/// [`wrap_module`] for a natural-height (`flow` or `fit_content`) prose editor,
/// sizing horizontally (`w_full`) without clamping height.
pub fn wrap_flat_module(assist: &Entity<Assist>, editor: impl IntoElement) -> impl IntoElement {
    wrap_at(assist, editor, true, true)
}

fn wrap_at(
    assist: &Entity<Assist>,
    editor: impl IntoElement,
    assist_first: bool,
    fit_content: bool,
) -> impl IntoElement {
    let (up, down, enter, esc) = (
        assist.clone(),
        assist.clone(),
        assist.clone(),
        assist.clone(),
    );
    let copy = assist.clone();
    let cut = assist.clone();
    let paste = assist.clone();
    let plain = assist.clone();
    // Where the editor is, for the relation lines and their composer.
    let viewport = {
        let probe = assist.clone();
        canvas(
            move |bounds, _, cx| probe.read(cx).relate.viewport.set(Some(bounds)),
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    };
    div()
        .when(fit_content, |d| d.w_full())
        .when(!fit_content, |d| d.size_full())
        .relative()
        .child(viewport)
        .capture_action(move |_: &gpui_prose::input::actions::Copy, window, cx| {
            if crate::clipboard::copy(&copy.read(cx).editor.clone(), false, window, cx) {
                cx.stop_propagation();
            }
        })
        .capture_action(move |_: &gpui_prose::input::actions::Cut, window, cx| {
            if crate::clipboard::copy(&cut.read(cx).editor.clone(), true, window, cx) {
                cx.stop_propagation();
            }
        })
        .capture_action(move |_: &gpui_prose::input::actions::Paste, window, cx| {
            // A web address over selected words links them; then Drifting's
            // own copy, then another program's formatting; else gpui-prose
            // pastes the plain text.
            let editor = paste.read(cx).editor.clone();
            if crate::clipboard::paste_link(&editor, window, cx)
                || crate::clipboard::paste(&editor, window, cx)
                || crate::clipboard::paste_html(&editor, window, cx)
            {
                cx.stop_propagation();
            }
        })
        // ⇧⌘V: only the text, past every formatted paste above and the
        // tables, images and files of the host's own ⌘V.
        .capture_action(move |_: &crate::clipboard::PasteAsPlainText, window, cx| {
            let editor = plain.read(cx).editor.clone();
            if crate::clipboard::paste_plain_text(&editor, window, cx) {
                cx.stop_propagation();
            }
        })
        .capture_action(move |_: &MoveUp, _, cx| {
            if up.read(cx).menu.is_some() {
                up.update(cx, |a, cx| a.move_selection(-1, cx));
                cx.stop_propagation();
            }
        })
        .capture_action(move |_: &MoveDown, _, cx| {
            if down.read(cx).menu.is_some() {
                down.update(cx, |a, cx| a.move_selection(1, cx));
                cx.stop_propagation();
            }
        })
        .capture_action(move |_: &Newline, window, cx| {
            if enter.read(cx).menu.is_some() {
                enter.update(cx, |a, cx| a.choose(None, window, cx));
                cx.stop_propagation();
            }
        })
        .capture_key_down(move |event: &KeyDownEvent, window, cx| {
            let key = event.keystroke.key.as_str();
            if key == "escape" {
                let a = esc.read(cx);
                if a.menu.is_some() || a.bar.is_some() || a.card.is_some() || a.relate.composing() {
                    let focus = a.editor.read(cx).focus_handle(cx);
                    window.focus(&focus, cx);
                    esc.update(cx, |a, cx| a.dismiss(cx));
                    cx.stop_propagation();
                }
                return;
            }
            if esc
                .read(cx)
                .menu
                .as_ref()
                .is_some_and(|m| m.kind == MenuKind::Material)
                && !event.keystroke.modifiers.modified()
            {
                match key {
                    "up" => {
                        esc.update(cx, |a, cx| {
                            let step = if a.menu.as_ref().is_some_and(|m| m.rows.len() > 3) {
                                -3
                            } else {
                                -1
                            };
                            a.move_selection(step, cx);
                        });
                        cx.stop_propagation();
                    }
                    "down" => {
                        esc.update(cx, |a, cx| {
                            let step = if a.menu.as_ref().is_some_and(|m| m.rows.len() > 3) {
                                3
                            } else {
                                1
                            };
                            a.move_selection(step, cx);
                        });
                        cx.stop_propagation();
                    }
                    "left" => {
                        let search_focused =
                            esc.read(cx).material_picker.as_ref().is_some_and(|p| {
                                p.search.read(cx).focus_handle(cx).is_focused(window)
                            });
                        if !search_focused {
                            esc.update(cx, |a, cx| a.move_selection(-1, cx));
                            cx.stop_propagation();
                        }
                    }
                    "right" => {
                        let search_focused =
                            esc.read(cx).material_picker.as_ref().is_some_and(|p| {
                                p.search.read(cx).focus_handle(cx).is_focused(window)
                            });
                        if !search_focused {
                            esc.update(cx, |a, cx| a.move_selection(1, cx));
                            cx.stop_propagation();
                        }
                    }
                    _ => {}
                }
            }
        })
        // A finger's: a tap on a name before the text has it, a held finger.
        .capture_any_mouse_down({
            let assist = assist.clone();
            move |event, window, cx| {
                if dr_ui::touch::is_phone(cx)
                    && assist.update(cx, |a, cx| a.phone_tap(event, window, cx))
                {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }
        })
        .child(phone::finger(assist.clone()))
        .on_mouse_up(gpui::MouseButton::Left, {
            let assist = assist.clone();
            move |event: &gpui::MouseUpEvent, _, cx| {
                if dr_ui::touch::is_phone(cx) {
                    return;
                }
                // A plain click on an entity link, or a plain/Cmd/Ctrl click on a URL link.
                let cmd_or_plain = !event.modifiers.modified()
                    || (event.modifiers.platform && !event.modifiers.shift && !event.modifiers.alt)
                    || (event.modifiers.control && !event.modifiers.shift && !event.modifiers.alt);
                if event.click_count == 1 && cmd_or_plain {
                    assist.update(cx, |a, cx| {
                        if a.editor.read(cx).selection().is_empty() {
                            if !event.modifiers.modified() && a.link_clicked(cx) {
                                return;
                            }
                            let _ = a.url_link_clicked(cx);
                        }
                    });
                }
            }
        })
        .map(|root| {
            if assist_first {
                root.child(assist.clone()).child(editor)
            } else {
                root.child(editor).child(assist.clone())
            }
        })
}

fn collect_picker_subtree(folders: &[AssetFolderInfo], root: &str, out: &mut HashSet<String>) {
    if !out.insert(root.to_owned()) {
        return;
    }
    for f in folders {
        if f.parent.as_deref() == Some(root) {
            collect_picker_subtree(folders, &f.id, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triggers_follow_the_rules() {
        assert_eq!(trigger("@"), Some((MenuKind::Mention, 0, String::new())));
        assert_eq!(trigger("他@叶"), Some((MenuKind::Mention, 1, "叶".into())));
        assert_eq!(trigger("见 @ye"), Some((MenuKind::Mention, 2, "ye".into())));
        assert_eq!(trigger("a@b"), None, "an e-mail address");
        assert_eq!(trigger("@叶 青"), None, "a space ends the query");
        assert_eq!(trigger("/h1"), Some((MenuKind::Slash, 0, "h1".into())));
        assert_eq!(trigger("文字 /h1"), Some((MenuKind::Slash, 3, "h1".into())));
        assert_eq!(trigger("／引"), Some((MenuKind::Slash, 0, "引".into())));
        assert_eq!(trigger("没有触发"), None);
        for written in [
            "时速60km/h",
            "时速60km／h",
            "and/or",
            "1/2",
            "见 http://a.com/b",
            "左/右",
            "正文/标题",
            "引/注",
            "/左/右",
        ] {
            assert_eq!(trigger(written), None, "{written}: a slash in a word");
        }
    }
}
