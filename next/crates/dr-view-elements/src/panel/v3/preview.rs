//! A board card's preview (r1205 B2; the author, 2026-12-05, 「都按推荐」
//! to the left-column prototype's question 5: its two switches 甲, and the
//! details the prototype settled for him as it wrote them).
//!
//! A card is its entry's page shrunk. Under the title line come the modules
//! of the entry's page in the page's order (the template's, then
//! 「下面的条目」 and 「挂在这里的条目」 where the template has none, as
//! `dr_shell::v3::page` mounts them), each as its 一块 laid out again at the
//! card's width in type a size smaller, a little room between them and no
//! module names. A module, a field or a row with nothing in it is left out.
//! The whole card stops at [`CARD_CAP`] and its last [`FADE`] fades out;
//! there is no floor: an entry with nothing filled is its title line.
//!
//! Only a module's kind (and a field's or block's type) decides how it is
//! drawn, never what the entry is or which template it has:
//!
//! - prose (a level's 说明 too): its opening, paragraph by paragraph, a
//!   heading in the strong face;
//! - fields and key/value rows: one row an item, the name left (every name
//!   on a card one width) and the value right: a choice's words, several
//!   joined by 「 · 」, aliases by 「、」, a switch a square seal, a colour a
//!   swatch, an entry its name over a sand stroke, a picture as below;
//! - patches: each its title and its words;
//! - a plot grid, too wide for a card: row by row, the row's name, then a
//!   row a cell (the column's name left, the cell right);
//! - a module of the author's own: its own 一块 box tree
//!   (`dr_view_module_look::card`);
//! - 「下面的条目」 and 「挂在这里的条目」: a count line as a board section's
//!   head writes it (「挂着 章 3」), then the names as small tiles;
//! - media: its pictures in a wrapping row.
//!
//! A picture is as wide as its cell, keeps its proportions and is no taller
//! than [`dr_view_module_look::card::PICTURE_HEIGHT`]. Not on a card: the
//! template's name, the level's 「显示」, the 「自动链接」 row, word counts.
//!
//! What every card of a book shows is read at once, off the UI thread, and
//! kept for the book ([`CardPreviews`]): a prose module's opening from the
//! index, never more paragraphs or characters than a card can show
//! ([`dr_store::Library::opening`]); patches, plot grids and the author's
//! modules from one read of the book document; pictures from the asset
//! library. It is read again when the book's snapshot moves on, and for an
//! entry whose prose was indexed again. Prose the index has nothing of yet
//! while it is behind on its document is indexed by the read first, for a
//! few hundred milliseconds a read; what is left after that waits at the
//! card's cap and is read again once indexed (r1206 G, `opening`).
use super::*;
use dr_model::custom_module::{
    LookSize, ModuleValue,
    values::{BlockValue, read_scope},
};
use dr_shell::{book::v3::BookV3, pages::PageViewHost};
use dr_ui::{components::color::parse_hex, sand::SandMask, tokens::Rgb};
use dr_view_module_look::{self as look, Names, Picture, Plan, Scope};
use dr_workspace::commands::v3::types;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

/// The tallest a card is, its title line included (Q2: at least 216 wide,
/// capped it is a standing index card; a 900-high window shows two and a
/// half capped cards a column).
pub const CARD_CAP: f32 = 280.0;
/// The stretch at the bottom of a capped card that fades out.
pub const FADE: f32 = 28.0;
/// The room round a preview: above it, at its sides, under it.
pub const PREVIEW_PAD: (f32, f32, f32) = (8.0, 12.0, 10.0);
/// Between two modules.
pub const PART_GAP: f32 = 9.0;
/// Between two prose paragraphs.
const PROSE_GAP: f32 = 5.0;
/// A prose module's opening is read up to this many paragraphs or
/// characters: more than the widest card shows under the cap.
const PROSE_PARAGRAPHS: usize = 16;
const PROSE_CHARS: usize = 2000;
/// A card builds no further than this. What a read brings is more than a
/// card can show (a chapter's opening is sixteen paragraphs; a card holds
/// a few lines), and laying out what the cap hides cost most of a frame
/// while a board scrolled, so a preview stops at the first block whose
/// [`least_height`] carries it past this. That bound never counts more
/// than the real height, so what is left out is certainly out of sight,
/// and the slack over the cap keeps a capped card's own height past the
/// cap -- its fade with it.
const BUILD_ROOM: f32 = CARD_CAP + 64.0;

/// What a card shows under its title line: its page's modules with
/// something in them, in the page's order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preview {
    pub parts: Vec<Part>,
}

impl Preview {
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }
}

/// One module as a card draws it.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    /// A prose module's opening: each paragraph's heading level (0 for a
    /// body paragraph) and its words. `waiting`: the module has a document
    /// the text index has not caught up with yet (a book just written, the
    /// samples on the first start), so its opening is still to come; the
    /// card keeps the room for it, down to its cap, and the opening fades
    /// in when it is read (r1206 G).
    Prose {
        module: String,
        paragraphs: Vec<(u8, String)>,
        waiting: bool,
    },
    /// A fields or key/value module: a row an item with a value.
    Rows(Vec<(String, Value)>),
    /// Each patch's title and words.
    Patches {
        module: String,
        items: Vec<(String, String)>,
    },
    /// A plot grid's rows with something in them: the row's name, then each
    /// filled cell's column name and words.
    Plot {
        module: String,
        rows: Vec<(String, Vec<(String, String)>)>,
    },
    /// 「下面的条目」 or 「挂在这里的条目」: the count line, then each
    /// entry's id and name.
    Entries {
        count: String,
        tiles: Vec<(String, String)>,
    },
    /// A media module's pictures.
    Pictures(Vec<Pic>),
    /// A module of the author's own, as its card look. Boxed: what it
    /// reads off the book is many times the size of any other block.
    Custom(Box<CustomPart>),
}

impl Part {
    /// What kind of block this is, for a test to name it by.
    pub fn kind(&self) -> &'static str {
        match self {
            Part::Prose { .. } => "prose",
            Part::Rows(_) => "rows",
            Part::Patches { .. } => "patches",
            Part::Plot { .. } => "plot",
            Part::Entries { .. } => "entries",
            Part::Pictures(_) => "pictures",
            Part::Custom(_) => "custom",
        }
    }
}

/// A field's or a key/value row's value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Text(String),
    /// A switch: on or off.
    Seal(bool),
    Swatch(Rgb),
    /// The names of the entries it points to.
    Entries(Vec<String>),
    Picture(Pic),
}

/// A picture of the asset library: its file once read, and its
/// proportions (width over height) when known.
#[derive(Clone, Debug, PartialEq)]
pub struct Pic {
    pub asset: String,
    pub path: Option<PathBuf>,
    pub ratio: Option<f32>,
}

impl Pic {
    fn asking(asset: &str) -> Self {
        Self {
            asset: asset.to_owned(),
            path: None,
            ratio: None,
        }
    }
}

/// A module of the author's own: as read off the book, then as its card
/// look ([`look::card::card_plan`]).
#[derive(Clone, Debug, PartialEq)]
pub struct CustomPart {
    pub module: String,
    /// The module it draws (`config.module`).
    copy: String,
    read: Option<CustomRead>,
    pub plan: Option<Plan>,
    /// Its pictures' proportions, by asset id.
    pub ratios: BTreeMap<String, f32>,
}

#[derive(Clone, Debug, PartialEq)]
struct CustomRead {
    module: ModuleValue,
    values: BTreeMap<String, BlockValue>,
    /// Each picture's name, file and proportions, by asset id.
    pictures: BTreeMap<String, (String, Option<PathBuf>, Option<f32>)>,
}

/// The previews of one book's cards as last read, by entry.
pub type Shown = Rc<HashMap<String, Rc<Preview>>>;

/// Every card preview of the book in front, as last read, and whether a
/// read is under way. One for the App: each board of the book (the left
/// column filled, an entry page's board) draws from it, and a board shown
/// again draws at once.
#[derive(Default)]
pub struct CardPreviews {
    book: String,
    /// The book snapshot's revision they were read at.
    revision: Option<String>,
    shown: Shown,
    /// Entries whose prose was indexed again since they were read.
    stale: BTreeSet<String>,
    reading: bool,
    _events: Option<dr_workspace::events::Subscription>,
    _watch: Option<Task<()>>,
}

impl Global for CardPreviews {}

impl CardPreviews {
    /// What a card draws for `entry`, as last read; none of it before the
    /// first read is done.
    pub fn of(cx: &App, entry: &str) -> Option<Rc<Preview>> {
        cx.try_global::<CardPreviews>()?.shown.get(entry).cloned()
    }

    /// Whether a read is under way.
    pub fn reading(cx: &App) -> bool {
        cx.try_global::<CardPreviews>()
            .is_some_and(|state| state.reading)
    }

    /// Whether `book`'s cards were read at all yet. Until they are, a
    /// board draws none of them: a card drawn before its preview is there
    /// would be drawn at a height it does not keep (r1206 G).
    pub fn read_once(cx: &App, book: &str) -> bool {
        cx.try_global::<CardPreviews>()
            .is_some_and(|state| state.book == book && state.revision.is_some())
    }
}

/// The previews of `page`'s book as last read: when they are behind the
/// book (or were never read), a read is asked for, and the boards are drawn
/// again when it is done.
///
/// A board asks for this while it draws, so the global is only taken hold
/// of when something really changes: taking it to write notifies everyone
/// watching it (the boards among them), and a draw that always did that
/// would draw for ever.
pub fn card_previews(page: &PageViewHost, cx: &mut App) -> Shown {
    let Some(v) = page.book.v3() else {
        return Shown::default();
    };
    let state = cx.try_global::<CardPreviews>();
    let same = state.is_some_and(|s| s.book == page.book_id);
    let (shown, behind, reading) = match state.filter(|_| same) {
        Some(s) => (
            s.shown.clone(),
            s.revision.as_deref() != Some(v.revision.as_str()) || !s.stale.is_empty(),
            s.reading,
        ),
        None => (Shown::default(), true, false),
    };
    if same && !(behind && !reading) {
        return shown;
    }
    let state = cx.default_global::<CardPreviews>();
    if !same {
        *state = CardPreviews {
            book: page.book_id.clone(),
            ..CardPreviews::default()
        };
    }
    if !state.reading {
        state.reading = true;
        let watch = state._events.is_none();
        let page = page.clone();
        cx.defer(move |cx| {
            if watch {
                watch_prose(&page, cx);
            }
            read(page, cx);
        });
    }
    shown
}

/// Marks an entry stale when its prose is indexed again (the book's
/// snapshot does not move for prose), a burst of them at once.
fn watch_prose(page: &PageViewHost, cx: &mut App) {
    let (tx, mut rx) = futures::channel::mpsc::unbounded::<String>();
    let events = page.library.subscribe(move |event| {
        if let dr_workspace::WsEvent::Local(change) = event
            && dr_workspace::is_text_index(change)
            && let Some((entry, _)) = change
                .key
                .strip_prefix("body:")
                .and_then(|rest| rest.split_once('/'))
        {
            let _ = tx.unbounded_send(entry.to_owned());
        }
    });
    let book = page.book_id.clone();
    let watch = cx.spawn(async move |cx| {
        use futures::StreamExt as _;
        while let Some(first) = rx.next().await {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(250))
                .await;
            let mut stale = BTreeSet::from([first]);
            while let Ok(more) = rx.try_recv() {
                stale.insert(more);
            }
            let book = book.clone();
            let gone = cx.update(|cx| {
                if cx
                    .try_global::<CardPreviews>()
                    .is_none_or(|s| s.book != book)
                {
                    return true;
                }
                cx.update_global::<CardPreviews, _>(|s, _| s.stale.extend(stale));
                false
            });
            if gone {
                break;
            }
        }
    });
    let state = cx.global_mut::<CardPreviews>();
    state._events = Some(events);
    state._watch = Some(watch);
}

/// Reads the previews `page`'s book is behind on: every entry when the
/// snapshot moved on, else the stale ones.
fn read(page: PageViewHost, cx: &mut App) {
    let Some(v) = page.book.v3() else {
        cx.global_mut::<CardPreviews>().reading = false;
        return;
    };
    let revision = v.revision.clone();
    let state = cx.global_mut::<CardPreviews>();
    let only = (state.revision.as_deref() == Some(revision.as_str()))
        .then(|| std::mem::take(&mut state.stale));
    if only.is_none() {
        state.stale.clear();
    }
    let asks = asks(v, only.as_ref(), cx);
    let lib = page.library.clone();
    let book = page.book_id.clone();
    let job = cx.background_spawn({
        let (lib, book) = (lib.clone(), book.clone());
        async move { fill(&lib, &book, asks) }
    });
    let snapshot = page.book.clone();
    cx.spawn(async move |cx| {
        let (read, later) = job.await;
        cx.update(|cx| finish(&book, revision, &snapshot, read, only.is_none(), cx));
        if later.is_empty() {
            return;
        }
        // The prose the read left waiting: indexed now, then read again.
        let entries = cx
            .background_spawn(async move {
                later
                    .into_iter()
                    .map(|(entry, doc)| {
                        let _ = lib.library().reindex_doc(&doc);
                        entry
                    })
                    .collect::<BTreeSet<_>>()
            })
            .await;
        cx.update(|cx| {
            if cx
                .try_global::<CardPreviews>()
                .is_some_and(|s| s.book == book)
            {
                cx.update_global::<CardPreviews, _>(|s, _| s.stale.extend(entries));
            }
        });
    })
    .detach();
}

/// Each live entry's parts as the book snapshot has them; what the snapshot
/// does not hold (prose, patches, plot grids, the author's modules,
/// pictures' files) is left for [`fill`].
fn asks(v: &BookV3, only: Option<&BTreeSet<String>>, cx: &App) -> Vec<(String, Vec<Part>)> {
    v.entries
        .iter()
        .filter(|e| e.deleted_at.is_none())
        .filter(|e| only.is_none_or(|o| o.contains(&e.id)))
        .map(|e| (e.id.clone(), page_parts(v, e, cx)))
        .collect()
}

/// An entry's page, module by module, as far as the snapshot has it.
fn page_parts(v: &BookV3, e: &types::Entry, cx: &App) -> Vec<Part> {
    let mut parts = Vec::new();
    let (mut below, mut hung) = (false, false);
    for spec in v.template_of(&e.id).map_or(&[][..], |t| &t.modules) {
        match spec.kind.as_str() {
            "prose" => parts.push(Part::Prose {
                module: spec.id.clone(),
                paragraphs: Vec::new(),
                waiting: false,
            }),
            "fields" => parts.push(Part::Rows(field_rows(v, e, spec, cx))),
            "kv" => parts.push(Part::Rows(
                e.kv.get(&spec.id)
                    .into_iter()
                    .flatten()
                    .filter(|r| !r.value.trim().is_empty())
                    .map(|r| (r.key.clone(), Value::Text(r.value.clone())))
                    .collect(),
            )),
            "patches" => parts.push(Part::Patches {
                module: spec.id.clone(),
                items: Vec::new(),
            }),
            "plot_grid" => parts.push(Part::Plot {
                module: spec.id.clone(),
                rows: Vec::new(),
            }),
            "media" => parts.push(Part::Pictures(
                e.media
                    .get(&spec.id)
                    .into_iter()
                    .flatten()
                    .filter(|m| !m.missing)
                    .map(|m| Pic::asking(&m.asset))
                    .collect(),
            )),
            "custom" => {
                if let Some(copy) = &spec.config.module {
                    parts.push(Part::Custom(Box::new(CustomPart {
                        module: spec.id.clone(),
                        copy: copy.clone(),
                        read: None,
                        plan: None,
                        ratios: BTreeMap::new(),
                    })));
                }
            }
            "children" if !below => {
                below = true;
                parts.extend(entries_part(v, e, false, cx));
            }
            "members" if !hung => {
                hung = true;
                parts.extend(entries_part(v, e, true, cx));
            }
            _ => {}
        }
    }
    // A template without them: after its modules, 「挂在这里的条目」 after
    // 「下面的条目」.
    if !below {
        parts.extend(entries_part(v, e, false, cx));
    }
    if !hung {
        parts.extend(entries_part(v, e, true, cx));
    }
    parts
}

/// A fields module's rows with a value, in its fields' order; the entry's
/// status by its name, as its page and its card have it, not as it is kept.
fn field_rows(
    v: &BookV3,
    e: &types::Entry,
    spec: &types::ModuleSpec,
    cx: &App,
) -> Vec<(String, Value)> {
    let Some(values) = e.fields.get(&spec.id) else {
        return Vec::new();
    };
    let missing = e.missing_files.get(&spec.id);
    let name = |id: &str| {
        v.entry(id)
            .filter(|t| t.deleted_at.is_none())
            .map(|t| t.title.clone())
    };
    spec.config
        .defs
        .iter()
        .filter_map(|def| {
            let value = values.get(&def.id)?;
            let text = || match value {
                types::FieldValue::Text(s) => Some(s.trim().to_owned()).filter(|s| !s.is_empty()),
                types::FieldValue::Number(n) => Some(number(*n)),
                _ => None,
            };
            let list = || match value {
                types::FieldValue::List(xs) => xs
                    .iter()
                    .map(|x| x.trim().to_owned())
                    .filter(|x| !x.is_empty())
                    .collect::<Vec<_>>(),
                types::FieldValue::Text(s) if !s.trim().is_empty() => vec![s.trim().to_owned()],
                _ => Vec::new(),
            };
            let shown = if spec.config.color_field.as_deref() == Some(def.id.as_str()) {
                text().and_then(|t| parse_hex(&t)).map(Value::Swatch)
            } else if spec.config.status_field.as_deref() == Some(def.id.as_str()) {
                text().map(|s| Value::Text(dr_shell::v3::card::status_label(&s, cx).to_string()))
            } else {
                match def.field_type.as_str() {
                    "toggle" => match value {
                        types::FieldValue::Bool(on) => Some(Value::Seal(*on)),
                        _ => None,
                    },
                    "multi_select" => Some(list())
                        .filter(|l| !l.is_empty())
                        .map(|l| Value::Text(l.join(" · "))),
                    "aliases" => Some(list())
                        .filter(|l| !l.is_empty())
                        .map(|l| Value::Text(l.join("、"))),
                    "entity_ref" => {
                        let names: Vec<String> = list().iter().filter_map(|id| name(id)).collect();
                        (!names.is_empty()).then_some(Value::Entries(names))
                    }
                    "image" => text()
                        .filter(|_| !missing.is_some_and(|m| m.contains(&def.id)))
                        .map(|asset| Value::Picture(Pic::asking(&asset))),
                    _ => text().map(Value::Text),
                }
            };
            shown.map(|s| (def.name.clone(), s))
        })
        .collect()
}

/// A number as a field shows it: whole numbers without a point.
fn number(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

/// 「下面的条目」 (`hung` false) or 「挂在这里的条目」, when it is on and
/// holds anything.
fn entries_part(v: &BookV3, e: &types::Entry, hung: bool, cx: &App) -> Option<Part> {
    let level = v.levels.get(&e.id)?;
    let on = if hung {
        v.accepts_members(&e.id)
    } else {
        e.level
    };
    let ids = if hung {
        &level.members
    } else {
        &level.children
    };
    let tiles: Vec<(String, String)> = ids
        .iter()
        .filter_map(|id| Some((id.clone(), v.entry(id)?.title.clone())))
        .collect();
    if !on || tiles.is_empty() {
        return None;
    }
    let count = if hung {
        dr_shell::v3::template_structure::hung_summary(v, ids, cx)
    } else {
        dr_shell::v3::template_structure::by_template(v, ids)
    };
    Some(Part::Entries { count, tiles })
}

/// How long one read spends indexing prose the text index has nothing of
/// yet before it leaves the rest waiting (r1206 G): a board draws no card
/// before the book's first read is in.
const INDEX_ROOM: Duration = Duration::from_millis(300);

/// The prose documents a read left waiting: (entry, document).
type Waiting = Vec<(String, String)>;

/// A prose module's opening as the text index has it. When the index has
/// nothing of it and is behind on its document (one written since the
/// library opened and its rebuild ran -- the samples on the first start --
/// or one come in by sync), the document is indexed first, as long as
/// `until` lasts, so the card has its opening from the first time it is
/// drawn; after that its opening is left waiting and the document put in
/// `later`, to be indexed once the read is in (r1206 G).
fn opening(
    lib: &dr_workspace::Workspace,
    entry: &str,
    module: &str,
    until: Instant,
    later: &mut Waiting,
) -> (Vec<(u8, String)>, bool) {
    let library = lib.library();
    let read = || {
        library
            .entry_module_opening(entry, module, PROSE_PARAGRAPHS, PROSE_CHARS)
            .unwrap_or_default()
    };
    let paragraphs = read();
    if !paragraphs.is_empty() {
        return (paragraphs, false);
    }
    let (Ok(eid), Ok(mid)) = (
        dr_model::id::EntryId::parse(entry),
        dr_model::id::ModuleId::parse(module),
    ) else {
        return (paragraphs, false);
    };
    let doc = dr_model::DocId::Body(dr_model::id::BodyDocId::new(eid, mid)).to_string();
    let behind = match library.head(&doc) {
        Ok(Some(head)) => match library.doc_stats(&doc) {
            Ok(Some(stats)) => stats.indexed_seq < head.seq,
            Ok(None) => true,
            Err(_) => false,
        },
        _ => false,
    };
    if !behind {
        return (paragraphs, false);
    }
    if Instant::now() < until {
        let _ = library.reindex_doc(&doc);
        return (read(), false);
    }
    later.push((entry.to_owned(), doc));
    (paragraphs, true)
}

/// What the snapshot does not hold, read off the UI thread; and the prose
/// documents [`opening`] left waiting, by entry.
fn fill(
    lib: &dr_workspace::Workspace,
    book: &str,
    mut asks: Vec<(String, Vec<Part>)>,
) -> (Vec<(String, Vec<Part>)>, Waiting) {
    let until = Instant::now() + INDEX_ROOM;
    let mut later = Vec::new();
    let mut patches: BTreeSet<(String, String)> = BTreeSet::new();
    let mut plots: BTreeSet<(String, String)> = BTreeSet::new();
    let mut customs: Vec<(String, String, String)> = Vec::new();
    let mut pictures = false;
    for (entry, parts) in &mut asks {
        for part in parts.iter_mut() {
            match part {
                Part::Prose {
                    module,
                    paragraphs,
                    waiting,
                } => {
                    (*paragraphs, *waiting) = opening(lib, entry, module, until, &mut later);
                }
                Part::Patches { module, .. } => {
                    patches.insert((entry.clone(), module.clone()));
                }
                Part::Plot { module, .. } => {
                    plots.insert((entry.clone(), module.clone()));
                }
                Part::Custom(c) => customs.push((entry.clone(), c.module.clone(), c.copy.clone())),
                Part::Pictures(_) => pictures = true,
                Part::Rows(rows) => {
                    pictures |= rows.iter().any(|(_, v)| matches!(v, Value::Picture(_)));
                }
                Part::Entries { .. } => {}
            }
        }
    }
    if patches.is_empty() && plots.is_empty() && customs.is_empty() && !pictures {
        return (asks, later);
    }
    let read = dr_editor::v3::read(lib, book, move |v| {
        let mut out = BookRead::default();
        if !patches.is_empty() {
            for p in v.patches() {
                let key = (p.entry.to_string(), p.module.to_string());
                if !patches.contains(&key) {
                    continue;
                }
                let title = p.title.unwrap_or_default().trim().to_owned();
                let body = p.body.trim().to_owned();
                if title.is_empty() && body.is_empty() {
                    continue;
                }
                out.patches.entry(key).or_default().push((title, body));
            }
        }
        if !plots.is_empty() {
            for g in v.plot_grids() {
                let key = (g.entry.to_string(), g.module.to_string());
                if !plots.contains(&key) {
                    continue;
                }
                let rows: Vec<_> = g
                    .rows
                    .iter()
                    .filter_map(|row| {
                        let cells: Vec<(String, String)> = g
                            .cols
                            .iter()
                            .filter_map(|col| {
                                let cell = g.cells.get(&(row.id.clone(), col.id.clone()))?.trim();
                                (!cell.is_empty()).then(|| (col.label.clone(), cell.to_owned()))
                            })
                            .collect();
                        (!cells.is_empty()).then(|| (row.label.clone(), cells))
                    })
                    .collect();
                if !rows.is_empty() {
                    out.plots.insert(key, rows);
                }
            }
        }
        for (entry, module, copy) in &customs {
            let (Ok(eid), Ok(mid), Ok(cid)) = (
                dr_model::id::EntryId::parse(entry),
                dr_model::id::ModuleId::parse(module),
                dr_model::id::CustomModuleId::parse(copy),
            ) else {
                continue;
            };
            let Some(value) = v.module_copy(&cid).and_then(|c| c.module().cloned()) else {
                continue;
            };
            let stored = v.custom_values(&eid, &mid);
            let values = read_scope(&value, None, &stored);
            out.customs
                .insert((entry.clone(), module.clone()), (value, values));
        }
        for a in v.assets() {
            let ratio = match (a.width, a.height) {
                (Some(w), Some(h)) if w > 0 && h > 0 => Some(w as f32 / h as f32),
                _ => None,
            };
            out.assets.insert(
                a.id.to_string(),
                Asset {
                    name: a.name,
                    picture: a.kind == dr_model::kind::AssetKind::Image,
                    ratio,
                },
            );
        }
        out
    });
    let Ok(read) = read else {
        return (asks, later);
    };
    let picture = |asset: &str| -> Option<Pic> {
        let known = read.assets.get(asset).filter(|a| a.picture)?;
        let (path, stored) = dr_view_page::custom::picture_with_ratio(lib, asset)?;
        Some(Pic {
            asset: asset.to_owned(),
            path: Some(path),
            ratio: known.ratio.or(stored),
        })
    };
    for (entry, parts) in &mut asks {
        for part in parts.iter_mut() {
            match part {
                Part::Patches { module, items } => {
                    if let Some(found) = read.patches.get(&(entry.clone(), module.clone())) {
                        *items = found.clone();
                    }
                }
                Part::Plot { module, rows } => {
                    if let Some(found) = read.plots.get(&(entry.clone(), module.clone())) {
                        *rows = found.clone();
                    }
                }
                Part::Custom(c) => {
                    if let Some((module, values)) =
                        read.customs.get(&(entry.clone(), c.module.clone()))
                    {
                        let mut wanted = Vec::new();
                        collect_images(values, &mut wanted);
                        let pictures = wanted
                            .into_iter()
                            .filter_map(|asset| {
                                let known = read.assets.get(&asset).filter(|a| a.picture)?;
                                let found = dr_view_page::custom::picture_with_ratio(lib, &asset);
                                let ratio = known.ratio.or(found.as_ref().and_then(|f| f.1));
                                let name = known.name.clone();
                                Some((asset, (name, found.map(|f| f.0), ratio)))
                            })
                            .collect();
                        c.read = Some(CustomRead {
                            module: module.clone(),
                            values: values.clone(),
                            pictures,
                        });
                    }
                }
                Part::Pictures(pics) => {
                    *pics = pics.iter().filter_map(|p| picture(&p.asset)).collect();
                }
                Part::Rows(rows) => {
                    rows.retain_mut(|(_, value)| match value {
                        Value::Picture(p) => match picture(&p.asset) {
                            Some(found) => {
                                *p = found;
                                true
                            }
                            None => false,
                        },
                        _ => true,
                    });
                }
                Part::Prose { .. } | Part::Entries { .. } => {}
            }
        }
    }
    (asks, later)
}

/// A plot grid's rows with something in them, as [`Part::Plot`] holds
/// them: each row's name and its filled cells' column names and words.
type PlotRows = Vec<(String, Vec<(String, String)>)>;

/// What one read of the book document gives the cards.
#[derive(Default)]
struct BookRead {
    patches: BTreeMap<(String, String), Vec<(String, String)>>,
    plots: BTreeMap<(String, String), PlotRows>,
    customs: BTreeMap<(String, String), (ModuleValue, BTreeMap<String, BlockValue>)>,
    assets: BTreeMap<String, Asset>,
}

/// An asset as the book records it.
struct Asset {
    name: String,
    picture: bool,
    /// Width over height.
    ratio: Option<f32>,
}

fn collect_images(values: &BTreeMap<String, BlockValue>, out: &mut Vec<String>) {
    for value in values.values() {
        match value {
            BlockValue::Image(id) => out.push(id.clone()),
            BlockValue::List(items) => {
                for item in items {
                    collect_images(&item.values, out);
                }
            }
            _ => {}
        }
    }
}

/// Entry and picture names for a module of the author's own, as the page
/// draws them.
struct CardNames<'a> {
    book: &'a BookV3,
    pictures: &'a BTreeMap<String, (String, Option<PathBuf>, Option<f32>)>,
}

impl Names for CardNames<'_> {
    fn entry(&self, id: &str) -> Option<String> {
        self.book
            .entry(id)
            .filter(|e| e.deleted_at.is_none())
            .map(|e| e.title.clone())
    }

    fn image(&self, id: &str) -> Option<Picture> {
        let (name, path, _) = self.pictures.get(id)?;
        Some(Picture {
            id: Some(id.to_owned()),
            name: name.clone(),
            path: path.clone(),
        })
    }
}

/// Keeps what was read: an author's module laid out as its card look, the
/// parts with nothing in them left out; a preview the same as before stays
/// the one drawn (its measured height with it).
fn finish(
    book: &str,
    revision: String,
    snapshot: &Rc<Book>,
    read: Vec<(String, Vec<Part>)>,
    all: bool,
    cx: &mut App,
) {
    let Some(state) = cx.try_global::<CardPreviews>() else {
        return;
    };
    if state.book != book {
        return;
    }
    let mut shown: HashMap<String, Rc<Preview>> = if all {
        HashMap::with_capacity(read.len())
    } else {
        (*state.shown).clone()
    };
    let old = state.shown.clone();
    for (entry, parts) in read {
        let mut preview = Preview {
            parts: parts
                .into_iter()
                .filter_map(|part| settled(part, snapshot, cx))
                .collect(),
        };
        preview.parts.shrink_to_fit();
        let kept = old
            .get(&entry)
            .filter(|p| ***p == preview)
            .cloned()
            .unwrap_or_else(|| Rc::new(preview));
        shown.insert(entry, kept);
    }
    cx.update_global::<CardPreviews, _>(|state, _| {
        state.shown = Rc::new(shown);
        state.revision = Some(revision);
        state.reading = false;
    });
}

/// `part` as a card keeps it, `None` when nothing in it is filled.
fn settled(part: Part, snapshot: &Rc<Book>, cx: &App) -> Option<Part> {
    let filled = match &part {
        Part::Prose {
            paragraphs,
            waiting,
            ..
        } => *waiting || !paragraphs.is_empty(),
        Part::Rows(rows) => !rows.is_empty(),
        Part::Patches { items, .. } => !items.is_empty(),
        Part::Plot { rows, .. } => !rows.is_empty(),
        Part::Entries { tiles, .. } => !tiles.is_empty(),
        Part::Pictures(pics) => !pics.is_empty(),
        Part::Custom(_) => true,
    };
    if !filled {
        return None;
    }
    let Part::Custom(mut c) = part else {
        return Some(part);
    };
    let read = c.read.take()?;
    let v = snapshot.v3()?;
    let names = CardNames {
        book: v,
        pictures: &read.pictures,
    };
    let scope = Scope::read(&read.values, &names);
    let plan = look::plan::plan(&read.module, &scope, LookSize::Block, &look::AppWords(cx));
    c.plan = Some(look::card::card_plan(&plan)?);
    c.ratios = read
        .pictures
        .iter()
        .filter_map(|(id, (_, _, ratio))| Some((id.clone(), (*ratio)?)))
        .collect();
    Some(Part::Custom(c))
}

/// The type sizes of a card's preview: the prototype's at the smallest
/// interface size, growing with the interface's text size as the page's do.
#[derive(Clone, Copy)]
pub(super) struct Sizes {
    /// A prose paragraph.
    prose: (f32, f32),
    /// A row's name, its width, a value.
    name: (f32, f32),
    name_width: f32,
    value: (f32, f32),
    /// A patch's title and words; a plot row's name.
    strong: (f32, f32),
    plot_row: (f32, f32),
    /// The count line and a tile of 「下面的条目」.
    count: (f32, f32),
    tile: (f32, f32),
}

impl Sizes {
    pub(super) fn of(s: &dr_ui::tokens::TypeScale) -> Self {
        let k = s.body - 14.0;
        let name = (10.5 + k, 16.0 + k);
        Sizes {
            prose: (12.0 + k, 18.0 + k),
            name,
            name_width: (52.0 * name.0 / 10.5).round(),
            value: (12.0 + k, 17.0 + k),
            strong: (12.0 + k, 17.0 + k),
            plot_row: (11.5 + k, 16.0 + k),
            count: (10.5 + k, 15.0 + k),
            tile: (11.5 + k, 17.0 + k),
        }
    }
}

/// What a card draws a mark with: the book's mark, or (when measuring) a
/// blank of the same size.
pub(super) enum Marks<'a> {
    Drawn(&'a Book),
    Blank,
}

impl Marks<'_> {
    pub(super) fn mark(&self, id: ElementId, entry: &str, size: f32) -> AnyElement {
        let slot = div().flex_none().size(px(size));
        match (self, entry_target(entry)) {
            (Marks::Drawn(book), Some(target)) => {
                let (mark, color) = book.mark(&target);
                slot.child(KindMark::new(id, mark).when_some(color, |m, c| m.color(c)))
                    .into_any_element()
            }
            _ => slot.into_any_element(),
        }
    }
}

/// A card's preview: its modules one after another, `id` naming it, as
/// wide as the card (`width`). `of` is the entry a test names its blocks
/// by; none of it when measuring. `arriving`: the prose modules whose
/// openings were waiting and have come, and how far in they have faded.
#[allow(clippy::too_many_arguments)]
pub(super) fn preview(
    id: &str,
    of: Option<&str>,
    preview: &Preview,
    width: f32,
    arriving: Option<(&[String], f32)>,
    marks: &Marks<'_>,
    theme: &Theme,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let mut z = Sizes::of(&theme.scale);
    if theme.touch() {
        // Four characters, no more: a phone's card is half its window.
        z.name_width = 4.0 * z.name.0 + 2.0;
    }
    let mut col = div()
        .flex()
        .flex_col()
        .gap(px(PART_GAP))
        .min_w_0()
        .pt(px(PREVIEW_PAD.0))
        .px(px(PREVIEW_PAD.1))
        .pb(px(PREVIEW_PAD.2));
    let inner = (width - 2.0 * PREVIEW_PAD.1).max(1.0);
    let mut least = PREVIEW_PAD.0 + PREVIEW_PAD.2;
    for (i, part) in preview.parts.iter().enumerate() {
        if least >= BUILD_ROOM {
            break;
        }
        if i > 0 {
            least += PART_GAP;
        }
        // A prose module is the one block a card routinely holds more of
        // than it shows, so it is cut paragraph by paragraph; the rest go
        // in whole.
        let take = match part {
            Part::Prose { waiting: true, .. } => {
                least += CARD_CAP;
                None
            }
            Part::Prose { paragraphs, .. } => {
                let line = z.prose.1.min(z.strong.1);
                let mut take = 0;
                for (_, words) in paragraphs {
                    take += 1;
                    least += line * least_lines(words, inner, z.prose.0);
                    if least >= BUILD_ROOM {
                        break;
                    }
                    least += PROSE_GAP;
                }
                Some(take)
            }
            _ => {
                least += least_height(part, inner, z);
                None
            }
        };
        let sel = of.map(|of| format!("v3-board-part-{of}-{i}-{}", part.kind()));
        let id = format!("{id}-{i}");
        let faded = match (part, arriving) {
            (Part::Prose { module, .. }, Some((modules, level))) if modules.contains(module) => {
                Some(level)
            }
            _ => None,
        };
        col = col.child(
            div()
                .flex_none()
                .min_w_0()
                .when_some(sel, |el, sel| el.debug_selector(move || sel.clone()))
                .when_some(faded, |el, level| el.opacity(level))
                .child(draw_part(&id, part, take, marks, z, theme, window, cx)),
        );
    }
    col
}

/// A lower bound on the width of `words` in ems: a wide (East Asian)
/// character nearly a whole em, anything else a fifth of one -- under the
/// narrowest glyph of either in any font we draw with, so the bound holds
/// whatever the text turns out to be.
fn least_ems(words: &str) -> f32 {
    words
        .chars()
        .map(|c| match c as u32 {
            0x1100..=0x115F
            | 0x2E80..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1F64F
            | 0x20000..=0x3FFFD => 0.9,
            _ => 0.2,
        })
        .sum()
}

/// A lower bound on the lines `words` wraps to at `width`.
fn least_lines(words: &str, width: f32, size: f32) -> f32 {
    (least_ems(words) * size / width).floor().max(1.0)
}

/// A lower bound on how tall `part` is drawn at `width`. A stretch whose
/// height is not known here (a picture, a module of the author's own)
/// counts as nothing: a bound short of the real height only builds more
/// than it had to.
fn least_height(part: &Part, width: f32, z: Sizes) -> f32 {
    match part {
        Part::Prose { waiting: true, .. } => CARD_CAP,
        Part::Prose { paragraphs, .. } => {
            let line = z.prose.1.min(z.strong.1);
            paragraphs
                .iter()
                .map(|(_, words)| line * least_lines(words, width, z.prose.0))
                .sum::<f32>()
                + PROSE_GAP * paragraphs.len().saturating_sub(1) as f32
        }
        // A row is one line at least, whatever its value turns out to be.
        Part::Rows(rows) => rows.len() as f32 * z.name.1.min(z.value.1),
        Part::Patches { items, .. } => items
            .iter()
            .map(|(title, words)| {
                let t = if title.is_empty() {
                    0.0
                } else {
                    z.strong.1 * least_lines(title, width, z.strong.0)
                };
                let w = if words.is_empty() {
                    0.0
                } else {
                    z.value.1 * least_lines(words, width, z.value.0)
                };
                t + w
            })
            .sum(),
        Part::Plot { rows, .. } => rows
            .iter()
            .map(|(_, cells)| z.plot_row.1 + cells.len() as f32 * z.name.1.min(z.value.1))
            .sum(),
        // Its tiles wrap, so one row of them is all the bound can hold.
        Part::Entries { .. } => z.count.1 + z.tile.1,
        Part::Pictures(_) | Part::Custom(_) => 0.0,
    }
}

fn text(size: (f32, f32), role: Role, ink: usize, theme: &Theme) -> Div {
    div()
        .min_w_0()
        .font_role(role)
        .type_px(size.0, size.1)
        .text_color(theme.palette.ink(ink).solid())
}

/// One module as a card draws it. `take`: how many of its items are built
/// at all (a prose module's paragraphs; see [`BUILD_ROOM`]).
#[allow(clippy::too_many_arguments)]
fn draw_part(
    id: &str,
    part: &Part,
    take: Option<usize>,
    marks: &Marks<'_>,
    z: Sizes,
    theme: &Theme,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    match part {
        // Its opening still to come: the card keeps the room for it, down
        // to its cap, so it stays as tall when it comes.
        Part::Prose { waiting: true, .. } => div().h(px(CARD_CAP)).into_any_element(),
        Part::Prose { paragraphs, .. } => {
            div()
                .flex()
                .flex_col()
                .gap(px(PROSE_GAP))
                .children(paragraphs.iter().take(take.unwrap_or(usize::MAX)).map(
                    |(heading, words)| {
                        if *heading > 0 {
                            text(z.strong, Role::Prose, 1, theme)
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(dr_ui::text::wrapped(words.clone()))
                        } else {
                            text(z.prose, Role::Prose, 2, theme)
                                .child(dr_ui::text::wrapped(words.clone()))
                        }
                    },
                ))
                .into_any_element()
        }
        Part::Rows(rows) => rows_of(
            rows.iter()
                .map(|(n, v)| (n.as_str(), draw_value(v, z, theme))),
            z,
            theme,
        ),
        Part::Patches { items, .. } => div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .children(items.iter().map(|(title, words)| {
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .when(!title.is_empty(), |el| {
                        el.child(
                            text(z.strong, Role::Prose, 1, theme)
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(dr_ui::text::wrapped(title.clone())),
                        )
                    })
                    .when(!words.is_empty(), |el| {
                        el.child(
                            text(z.value, Role::Prose, 2, theme)
                                .child(dr_ui::text::wrapped(words.clone())),
                        )
                    })
            }))
            .into_any_element(),
        Part::Plot { rows, .. } => div()
            .flex()
            .flex_col()
            .children(rows.iter().enumerate().map(|(i, (name, cells))| {
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .when(i > 0, |el| el.mt(px(4.0)))
                    .child(
                        text(z.plot_row, Role::Prose, 1, theme)
                            .mb(px(2.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(dr_ui::text::wrapped(name.clone())),
                    )
                    .child(rows_of(
                        cells.iter().map(|(col, cell)| {
                            (
                                col.as_str(),
                                draw_value(&Value::Text(cell.clone()), z, theme),
                            )
                        }),
                        z,
                        theme,
                    ))
            }))
            .into_any_element(),
        Part::Entries { count, tiles } => div()
            .flex()
            .flex_col()
            .min_w_0()
            .child(
                text(z.count, Role::Index, 4, theme)
                    .tabular_nums()
                    .mb(px(3.0))
                    .child(dr_ui::text::wrapped(count.clone())),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap_x(px(10.0))
                    .gap_y(px(2.0))
                    .min_w_0()
                    .children(tiles.iter().map(|(entry, title)| {
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(5.0))
                            .min_w_0()
                            .max_w_full()
                            .child(marks.mark(
                                SharedString::from(format!("{id}-tile-{entry}")).into(),
                                entry,
                                10.0,
                            ))
                            .child(
                                text(z.tile, Role::Ui, 2, theme)
                                    .child(dr_ui::text::wrapped(title.clone())),
                            )
                    })),
            )
            .into_any_element(),
        Part::Pictures(pics) => div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(4.0))
            .min_w_0()
            .children(pics.iter().filter_map(|pic| {
                Some(look::card::picture(
                    pic.path.clone()?,
                    pic.ratio.unwrap_or(1.0),
                    theme,
                ))
            }))
            .into_any_element(),
        Part::Custom(c) => match &c.plan {
            Some(plan) => {
                let ratios = &c.ratios;
                let ratio = |pic: &Picture| pic.id.as_ref().and_then(|id| ratios.get(id)).copied();
                look::paint::paint_card(
                    SharedString::from(format!("{id}-look")),
                    plan,
                    look::card::card_theme(*theme),
                    &ratio,
                    window,
                    cx,
                )
            }
            None => div().into_any_element(),
        },
    }
}

/// Rows of names and values: every name one width.
fn rows_of<'a>(
    rows: impl Iterator<Item = (&'a str, AnyElement)>,
    z: Sizes,
    theme: &Theme,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(3.0))
        .min_w_0()
        .children(rows.map(|(name, value)| {
            div()
                .flex()
                .flex_row()
                .items_start()
                .gap(px(8.0))
                .min_w_0()
                .child(
                    text(z.name, Role::Index, 4, theme)
                        .flex_none()
                        .w(px(z.name_width))
                        .pt(px(1.0))
                        .child(dr_ui::text::wrapped(name.to_owned())),
                )
                .child(div().flex_1().min_w_0().child(value))
        }))
        .into_any_element()
}

fn draw_value(value: &Value, z: Sizes, theme: &Theme) -> AnyElement {
    let p = theme.palette;
    match value {
        Value::Text(words) => text(z.value, Role::Prose, 2, theme)
            .child(dr_ui::text::wrapped(words.clone()))
            .into_any_element(),
        Value::Seal(on) => {
            let (mask, strength) = if *on {
                (SandMask::MarkSquare, 0.85)
            } else {
                (SandMask::MarkSquareHollow, 0.5)
            };
            div()
                .h(px(z.value.1))
                .flex()
                .items_center()
                .child(
                    svg()
                        .path(mask.shared_path())
                        .size(px(11.0))
                        .flex_none()
                        .text_color(p.sand_on(p.ink(2), p.page).alpha(strength)),
                )
                .into_any_element()
        }
        Value::Swatch(color) => div()
            .h(px(z.value.1))
            .flex()
            .items_center()
            .child(
                div()
                    .size(px(12.0))
                    .rounded(px(2.0))
                    .bg(color.solid())
                    .border(px(dr_ui::tokens::surface::HAIRLINE))
                    .border_color(p.ink(1).alpha(0.2)),
            )
            .into_any_element(),
        Value::Entries(names) => text(z.value, Role::Prose, 2, theme)
            .flex()
            .flex_row()
            .flex_wrap()
            .gap_x(px(6.0))
            .children(names.iter().map(|name| {
                div().relative().child(name.clone()).child(
                    div()
                        .absolute()
                        .left_0()
                        .right(px(-2.0))
                        .bottom(px(-2.0))
                        .h(px(4.0))
                        .child(
                            svg()
                                .path(SandMask::Ul.shared_path())
                                .size_full()
                                .text_color(p.sand_on(p.ink(3), p.page).alpha(0.55)),
                        ),
                )
            }))
            .into_any_element(),
        Value::Picture(pic) => match &pic.path {
            Some(path) => look::card::picture(path.clone(), pic.ratio.unwrap_or(1.0), theme)
                .into_any_element(),
            None => div().into_any_element(),
        },
    }
}

#[cfg(test)]
mod tests {
    // Named one by one: the module's own glob reaches `dr_ui`'s prelude,
    // whose `test` the `#[test]` attribute would resolve to instead.
    use super::{Part, Sizes, Value, least_ems, least_height, least_lines};

    /// What the compact index estimates a name's width at
    /// (`panel::name_units`): a CJK character a whole em, Latin 0.62, a
    /// space 0.35. [`least_ems`] must stay under it for every kind of
    /// text, or a card would stop building before the cap and come out
    /// short of what it should show.
    fn estimate(words: &str) -> f32 {
        words
            .chars()
            .map(|c| {
                if c == ' ' {
                    0.35
                } else if c.is_ascii() {
                    0.62
                } else {
                    1.0
                }
            })
            .sum()
    }

    #[test]
    fn what_a_card_builds_is_bounded_from_below() {
        for words in [
            "It is a truth universally acknowledged, that a single man in \
             possession of a good fortune, must be in want of a wife.",
            "第一幕 · 雨夜",
            "混着 Latin 和汉字的一段，还有 émile 这样的字母。",
            "   ",
            "x",
            "",
        ] {
            assert!(
                least_ems(words) <= estimate(words) + f32::EPSILON,
                "{words:?}: {} is not under {}",
                least_ems(words),
                estimate(words)
            );
        }
        // A paragraph is one line at least, and a long one more than one
        // at a card's width (216 at the narrowest, less its insets).
        assert_eq!(least_lines("", 192.0, 12.0), 1.0);
        assert_eq!(least_lines("x", 192.0, 12.0), 1.0);
        let long = "第一幕的雨夜里，".repeat(12);
        let lines = least_lines(&long, 192.0, 12.0);
        assert!(lines >= 5.0, "{lines}");
    }

    #[test]
    fn a_block_whose_height_is_not_known_here_counts_as_nothing() {
        let z = Sizes::of(&dr_ui::tokens::TypeScale::STANDARD);
        assert_eq!(least_height(&Part::Pictures(Vec::new()), 192.0, z), 0.0);
        // A row is a line at least, so a card of filled fields does bound
        // itself and stops building where the cap hides the rest.
        let rows = Part::Rows(vec![
            ("名字".into(), Value::Text("林".into())),
            ("性别".into(), Value::Text("女".into())),
        ]);
        assert!(least_height(&rows, 192.0, z) >= 2.0 * 15.0);
    }
}
