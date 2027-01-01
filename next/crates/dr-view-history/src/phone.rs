//! An entry's history under a finger: the paper itself as it was, over a
//! row of ticks, one for each snapshot (`docs/rust-rewrite/phone.md`).
//!
//! The same [`EntryHistoryDialog`] as the desktop's: its list, its save, its
//! restore and the guards of one. Only what is drawn differs, and one more
//! thing is read: the versions themselves, off the main thread, a few to
//! each side of the finger, so that the paper follows it tick by tick. While
//! one is still being read the paper keeps the last that is ready.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Local;
use dr_doc::prose::{EmbedView, FileEmbedLook, ProseReader};
use dr_editor::{DriftingExtension, LinkTargets};
use dr_i18n::keys;
use dr_model::{
    id::DocId,
    v3::{EmbedAlign, EmbedSize},
};
use dr_ui::{
    Theme, anim,
    components::{Button, Loading, scroll_y},
    fonts::{Role, weight},
    sand::{self, Icon, MARK_SLOT, MarkLook, paint_kind_mark},
    style::DrStyled,
    tokens::{Palette, Rgb, TypeScale, radius, surface::HAIRLINE},
    touch,
};
use dr_workspace::{
    Actor, Workspace,
    commands::{
        asset::{AssetGet, AssetGetIn},
        v3::snapshots as api,
    },
    naming,
};
use gpui::{prelude::*, *};
use gpui_prose::{
    Book, Chapter, ChapterSlots, EmbedViews, ProseDoc, ProseEditor, ProseSource, ProseStyle,
    layout::Item,
    schema,
    text::{Anchor, Edit, EditResult, Resolved, SourceEvent, SourceParagraph, read_paragraphs},
};
use loro::LoroDoc;

use super::{EntryHistoryDialog, HistoryEvent, PreviewValue, preview_bodies, preview_facts};
use crate::{
    model,
    strip::{self, Day, Strip},
};

/// The text's distance from the window's sides (the phone's paper).
const INSET: f32 = 26.0;
/// The title's size and line, the paper's own.
const TITLE: (f32, f32) = (25.0, 34.0);
/// The mark before the title, and the room after it.
const MARK: f32 = 18.0;
const MARK_GAP: f32 = 10.0;
/// The ticks' distance from the window's sides.
const PAD: f32 = 20.0;
/// The room the ticks and the days' names under them take.
const TICKS: f32 = 62.0;
const TICKS_FOOT: f32 = 20.0;
/// How tall a tick is: any, the first of its day, the one shown.
const TICK: [f32; 3] = [14.0, 22.0, 36.0];
/// The paper fades out over this above what stands at the foot, and under
/// the page's head.
const FADE: f32 = 34.0;
const FADE_HEAD: f32 = 10.0;
/// A picture is no taller than on the paper.
const PICTURE: f32 = 520.0;
/// Versions held ready to each side of the finger, and held at most.
const NEAR: usize = 6;
const HELD: usize = 24;
/// A finger rests this long at an end of the ticks before the rest is drawn
/// in, so that a tap there chooses one tick.
const REST: Duration = Duration::from_millis(280);

/// What of a snapshot the paper shows.
pub(super) struct Version {
    words: u64,
    content: Content,
    /// Its fields and the like, as the desktop lists them; `None` until the
    /// whole of it is read.
    facts: Facts,
}

/// What an entry kept beside its bodies, once it is read.
type Facts = Rc<RefCell<Option<Vec<(String, PreviewValue)>>>>;

enum Content {
    /// Its prose, not drawn yet.
    Read(Vec<Body>),
    Drawn(Box<Drawn>),
    /// An entry with no prose of its own.
    Bare,
    Failed(String),
}

struct Drawn {
    editor: Entity<ProseEditor>,
    style: ProseStyle,
    last: usize,
}

/// One of its proses.
struct Body {
    /// Its module, where there is more than one.
    name: Option<String>,
    doc: ProseDoc,
    embeds: HashMap<String, Embed>,
}

#[derive(Clone)]
enum Embed {
    Table {
        header: bool,
        rows: Vec<Vec<SharedString>>,
    },
    Picture {
        path: Option<PathBuf>,
        /// Its width to its height, where that is known.
        shape: Option<f32>,
        look: FileEmbedLook,
    },
    /// A file that is not a picture, by its name.
    File(SharedString),
}

/// What reading one brings back.
struct Read {
    words: u64,
    bodies: Vec<Body>,
    /// The whole snapshot, where it had to be read for the paper already.
    whole: Option<api::PreviewOut>,
}

/// Reads versions, on a background thread: a copy of each prose, once,
/// moved from one version to the next.
#[derive(Default)]
pub(super) struct Reader {
    copies: HashMap<String, LoroDoc>,
}

impl Reader {
    fn read(
        &mut self,
        lib: &Workspace,
        target: &api::EntryIn,
        point: &api::Point,
    ) -> Result<Read, String> {
        // One prose needs nothing but itself. No prose: the entry's fields
        // are all there is to show; several: their names are in the
        // template as it was.
        let whole = if point.bodies.len() == 1 {
            None
        } else {
            let input = api::PointIn {
                target: target.clone(),
                point: point.id.clone(),
            };
            let out = lib.run::<api::Preview>(&Actor::User, input);
            Some(out.map_err(|e| e.to_string())?.output)
        };
        let names: HashMap<String, String> = whole
            .iter()
            .flat_map(|w| {
                w.bodies
                    .iter()
                    .map(|b| b.doc.clone())
                    .zip(preview_bodies(w))
            })
            .map(|(doc, (name, _))| (doc, name))
            .collect();
        let mut out = Read {
            words: 0,
            bodies: Vec::new(),
            whole,
        };
        for (id, version) in &point.bodies {
            let doc = self.at(lib, id, version)?;
            let doc_id = DocId::parse(id).map_err(|e| e.to_string())?;
            let prose = ProseReader::from_loro(doc_id, doc).map_err(|e| e.to_string())?;
            let view = prose.view();
            out.words += dr_text::count_words(&dr_text::plain_text(&view));
            let embeds = view
                .embed_refs()
                .into_iter()
                .filter_map(|(_, id)| {
                    let embed = embed(lib, &target.book, view.embed(&id)?)?;
                    Some((id.as_str().to_owned(), embed))
                })
                .collect();
            let paragraphs = read_paragraphs(&doc.get_text(schema::BODY).to_delta());
            out.bodies.push(Body {
                name: names.get(id).cloned().filter(|n| !n.is_empty()),
                doc: ProseDoc::open(Box::new(Frozen(paragraphs))),
                embeds,
            });
        }
        Ok(out)
    }

    #[cfg(test)]
    pub(super) fn text(
        &mut self,
        lib: &Workspace,
        target: &api::EntryIn,
        point: &api::Point,
    ) -> (u64, String) {
        let read = self.read(lib, target, point).unwrap();
        let text = read.bodies.iter().map(|b| b.doc.plain_text()).collect();
        (read.words, text)
    }

    /// The copy of `id` as it was at `version`.
    fn at(&mut self, lib: &Workspace, id: &str, version: &str) -> Result<&LoroDoc, String> {
        let at = naming::frontiers_from_hex(version).map_err(|e| e.to_string())?;
        // A copy from before a snapshot saved since does not know it.
        let known = self
            .copies
            .get(id)
            .is_some_and(|doc| doc.checkout(&at).is_ok());
        if !known {
            let doc = lib
                .library()
                .load_copy_at(id, &at)
                .map_err(|e| e.to_string())?;
            self.copies.insert(id.to_owned(), doc);
        }
        Ok(&self.copies[id])
    }
}

fn embed(lib: &Workspace, book: &str, view: EmbedView) -> Option<Embed> {
    match view {
        EmbedView::Table {
            cols,
            rows,
            cells,
            header_row,
            ..
        } => Some(Embed::Table {
            header: header_row,
            rows: rows
                .iter()
                .map(|row| {
                    let cell = |col: &dr_doc::prose::TableLine| {
                        cells
                            .get(&(row.id.clone(), col.id.clone()))
                            .cloned()
                            .unwrap_or_default()
                            .into()
                    };
                    cols.iter().map(cell).collect()
                })
                .collect(),
        }),
        EmbedView::Asset { asset, look, .. } => {
            use dr_store::asset::Variant;
            let asset = asset?;
            let input = AssetGetIn {
                book: book.to_owned(),
                id: asset.to_string(),
                usages: false,
            };
            let info = lib.run::<AssetGet>(&Actor::User, input).ok()?.output;
            if info.kind != "image" {
                return Some(Embed::File(info.name.into()));
            }
            let path = [Variant::Display, Variant::Source, Variant::Thumbnail]
                .into_iter()
                .find_map(|v| lib.library().asset(asset.as_str(), v).ok().flatten())
                .map(|record| record.path);
            let shape = info
                .width
                .zip(info.height)
                .filter(|(w, h)| *w > 0 && *h > 0)
                .map(|(w, h)| w as f32 / h as f32);
            Some(Embed::Picture { path, shape, look })
        }
        EmbedView::Other { .. } => None,
    }
}

/// A prose that is over: read, never written.
struct Frozen(Vec<SourceParagraph>);

impl ProseSource for Frozen {
    fn read_all(&self) -> Vec<SourceParagraph> {
        self.0.clone()
    }
    fn read(&self, range: std::ops::Range<usize>) -> Vec<SourceParagraph> {
        let mut at = 0;
        let mut out = Vec::new();
        for p in &self.0 {
            let end = at + p.text.chars().count() + 1;
            if at < range.end && end > range.start {
                out.push(p.clone());
            }
            at = end;
        }
        out
    }
    fn take_events(&mut self) -> Vec<SourceEvent> {
        Vec::new()
    }
    fn edit(&mut self, _: Edit<'_>, _: &str) -> EditResult {
        EditResult::default()
    }
    fn undo_item(&mut self) -> bool {
        false
    }
    fn redo_item(&mut self) -> bool {
        false
    }
    fn anchor(&self, _: std::ops::Range<usize>) -> Option<Anchor> {
        None
    }
    fn resolve(&self, _: &Anchor) -> Option<Resolved> {
        None
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

/// Where in the text the reader is, in any version of it: the paragraph at
/// the head of the page and those before it, nearest first.
#[derive(Clone, Default)]
struct Place {
    chapter: usize,
    /// Empty over the first paragraph: the title.
    paragraphs: Vec<String>,
    offset: Pixels,
}

impl Place {
    fn of(editor: &ProseEditor) -> Place {
        let top = editor.list_state().logical_scroll_top();
        let book = editor.book();
        let (chapter, line) = match book.item(top.item_ix.min(book.item_count().max(1) - 1)) {
            Item::Title(chapter) => (chapter, None),
            Item::Line(chapter, line) => (chapter, Some(line)),
            Item::End(chapter) => {
                let lines = book.chapters[chapter].doc.lines().len();
                (chapter, lines.checked_sub(1))
            }
        };
        let lines = book.chapters[chapter].doc.lines();
        Place {
            chapter,
            paragraphs: line
                .map(|line| {
                    let before = lines[..=line.min(lines.len().saturating_sub(1))].iter();
                    before
                        .rev()
                        .filter_map(|l| l.bid().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
            offset: top.offset_in_item,
        }
    }

    fn put(&self, editor: &ProseEditor) {
        let book = editor.book();
        let Some(chapter) = book.chapters.get(self.chapter) else {
            return;
        };
        let found = self
            .paragraphs
            .iter()
            .enumerate()
            .find_map(|(i, bid)| Some((i, chapter.doc.line_by_bid(bid)?)));
        let (item_ix, exact) = match found {
            Some((i, line)) => (book.line_item(self.chapter, line), i == 0),
            None => (book.chapter_item(self.chapter), self.paragraphs.is_empty()),
        };
        editor.list_state().scroll_to(ListOffset {
            item_ix,
            offset_in_item: if exact { self.offset } else { px(0.0) },
        });
    }
}

/// The finger on the ticks.
#[derive(Clone, Copy)]
struct Finger {
    /// From the ticks' left.
    x: f32,
    /// Since when it is at the end it is at, and when the ticks last moved
    /// under it.
    resting: Instant,
    moved: Instant,
}

pub(super) struct Phone {
    mark: Option<(sand::Kind, Option<Rgb>)>,
    /// The snapshots, oldest first, and which begin a day.
    ticks: Vec<api::Point>,
    starts: Vec<usize>,
    versions: HashMap<String, Version>,
    shown: Option<String>,
    scroll: f32,
    finger: Option<Finger>,
    place: Place,
    /// The reader moved the page since `place` was taken.
    paged: Rc<Cell<bool>>,
    reader: Arc<Mutex<Reader>>,
    reading: Option<Task<()>>,
    guarding: Option<(String, Task<()>)>,
    links: Option<Rc<DriftingExtension>>,
    /// The page is off the window; it closes once what it saves is saved.
    pub(super) left: bool,
    /// How long a read takes, for a test to see what is shown meanwhile.
    #[cfg(test)]
    pub(super) slow: Duration,
}

impl Phone {
    pub(super) fn new() -> Phone {
        Phone {
            mark: None,
            ticks: Vec::new(),
            starts: Vec::new(),
            versions: HashMap::new(),
            shown: None,
            scroll: 0.0,
            finger: None,
            place: Place::default(),
            paged: Rc::default(),
            reader: Arc::default(),
            reading: None,
            guarding: None,
            links: None,
            left: false,
            #[cfg(test)]
            slow: Duration::ZERO,
        }
    }

    fn tick(&self, id: &str) -> Option<usize> {
        self.ticks.iter().position(|p| p.id == id)
    }

    fn ready(&self, id: &str) -> bool {
        self.versions.contains_key(id)
    }

    #[cfg(test)]
    pub(super) fn is_reading(&self) -> bool {
        self.reading.is_some()
    }

    #[cfg(test)]
    pub(super) fn facts(&self) -> Option<Vec<(String, PreviewValue)>> {
        let version = self.versions.get(self.shown.as_ref()?)?;
        version.facts.borrow().clone()
    }

    /// Drops the versions furthest from the finger past [`HELD`].
    fn let_go(&mut self, chosen: usize) {
        while self.versions.len() > HELD {
            let furthest = self
                .versions
                .keys()
                .filter(|id| Some(*id) != self.shown.as_ref())
                .max_by_key(|id| self.tick(id).map_or(usize::MAX, |i| i.abs_diff(chosen)))
                .cloned();
            let Some(id) = furthest else { break };
            self.versions.remove(&id);
        }
    }
}

impl EntryHistoryDialog {
    /// The entry's own mark, drawn before its title on a phone.
    pub fn set_mark(&mut self, kind: sand::Kind, color: Option<Rgb>) {
        if let Some(phone) = &mut self.phone {
            phone.mark = Some((kind, color));
        }
    }

    /// Whether this is the page a finger slides through (a phone's).
    pub fn is_page(&self) -> bool {
        self.phone.is_some()
    }

    /// The snapshot the finger is on.
    pub fn chosen(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    /// The snapshot the paper shows.
    pub fn shown(&self) -> Option<&str> {
        self.phone.as_ref()?.shown.as_deref()
    }

    /// The text the paper shows.
    pub fn shown_text(&self, cx: &App) -> Option<String> {
        let phone = self.phone.as_ref()?;
        match &phone.versions.get(phone.shown.as_ref()?)?.content {
            Content::Drawn(drawn) => {
                let chapters = &drawn.editor.read(cx).book().chapters;
                Some(chapters.iter().map(|c| c.doc.plain_text()).collect())
            }
            _ => None,
        }
    }

    /// The list was read: its ticks, and a choice where there is none.
    pub(super) fn points_read(&mut self, cx: &mut Context<Self>) {
        let Some(phone) = &mut self.phone else { return };
        if phone.left {
            cx.emit(HistoryEvent::Close);
            return;
        }
        let mut ticks = self.points.clone().unwrap_or_default();
        ticks.reverse();
        ticks.sort_by_key(|p| p.ts);
        let ts: Vec<i64> = ticks.iter().map(|p| p.ts).collect();
        phone.starts = strip::day_starts(&Local, &ts);
        phone
            .versions
            .retain(|id, _| ticks.iter().any(|p| &p.id == id));
        let newest = ticks.last().map(|p| p.id.clone());
        phone.ticks = ticks;
        if self.selected.is_none() {
            phone.scroll = 0.0;
            self.selected = newest;
        }
        self.next_read(cx);
    }

    /// The finger is on `id`.
    fn choose(&mut self, id: String, cx: &mut Context<Self>) {
        if self.selected.as_ref() == Some(&id) {
            return;
        }
        let Some(phone) = &mut self.phone else { return };
        // One that could not be read is read again.
        if matches!(phone.versions.get(&id), Some(v) if matches!(v.content, Content::Failed(_))) {
            phone.versions.remove(&id);
        }
        phone.guarding = None;
        self.selected = Some(id);
        self.preview = None;
        self.confirming = false;
        self.error = None;
        self.next_read(cx);
        cx.notify();
    }

    /// Reads what is wanted next: the version under the finger, then those
    /// beside it; and once the finger rests, the whole of the chosen one,
    /// with what restoring it needs.
    pub(super) fn next_read(&mut self, cx: &mut Context<Self>) {
        let Some(chosen) = self.selected.clone() else {
            return;
        };
        let Some(phone) = &mut self.phone else { return };
        let Some(at) = phone.tick(&chosen) else {
            return;
        };
        if phone.reading.is_none() {
            let next = strip::wanted(phone.ticks.len(), at, NEAR)
                .map(|i| &phone.ticks[i])
                .find(|p| !phone.ready(&p.id))
                .cloned();
            if let Some(point) = next {
                let (lib, target) = (self.lib.clone(), self.target.clone());
                let reader = phone.reader.clone();
                #[cfg(test)]
                let slow = cx.background_executor().timer(phone.slow);
                phone.reading = Some(cx.spawn(async move |this, cx| {
                    #[cfg(test)]
                    slow.await;
                    let id = point.id.clone();
                    let read = cx
                        .background_executor()
                        .spawn(async move {
                            let mut reader = reader.lock().unwrap_or_else(|e| e.into_inner());
                            reader.read(&lib, &target, &point)
                        })
                        .await;
                    this.update(cx, |d, cx| d.version_read(id, read, cx)).ok();
                }));
            }
        }
        let resting = phone.finger.is_none() || self.confirming;
        let guarded = self.preview.as_ref().is_some_and(|p| p.point.id == chosen)
            || self.error.is_some()
            || phone.guarding.as_ref().is_some_and(|(id, _)| *id == chosen);
        let shows = matches!(phone.versions.get(&chosen), Some(v) if !matches!(v.content, Content::Failed(_)));
        if resting && !guarded && shows && !self.busy {
            let (lib, input) = (
                self.lib.clone(),
                api::PointIn {
                    target: self.target.clone(),
                    point: chosen.clone(),
                },
            );
            let task = cx.spawn(async move |this, cx| {
                let read = cx
                    .background_executor()
                    .spawn(async move { lib.run::<api::Preview>(&Actor::User, input) })
                    .await;
                this.update(cx, |d, cx| {
                    if let Some(phone) = &mut d.phone {
                        phone.guarding = None;
                    }
                    match read {
                        Ok(out) => d.whole_read(out.output, cx),
                        Err(e) => {
                            d.confirming = false;
                            d.unread(&e);
                        }
                    }
                    cx.notify();
                })
                .ok();
            });
            phone.guarding = Some((chosen, task));
        }
    }

    fn version_read(&mut self, id: String, read: Result<Read, String>, cx: &mut Context<Self>) {
        let Some(phone) = &mut self.phone else { return };
        phone.reading = None;
        let (version, whole) = match read {
            Ok(read) => (
                Version {
                    words: read.words,
                    content: if read.bodies.is_empty() {
                        Content::Bare
                    } else {
                        Content::Read(read.bodies)
                    },
                    facts: Rc::default(),
                },
                read.whole,
            ),
            Err(e) => {
                log::warn!("a saved version could not be read: {e}");
                (
                    Version {
                        words: 0,
                        content: Content::Failed(
                            self.strings.t(keys::entry_snapshot::UNREADABLE).into(),
                        ),
                        facts: Rc::default(),
                    },
                    None,
                )
            }
        };
        if phone.tick(&id).is_some() {
            if let Some(whole) = &whole {
                *version.facts.borrow_mut() = Some(preview_facts(whole, &self.strings));
            }
            phone.versions.insert(id, version);
        }
        let chosen = self.selected.as_deref().and_then(|id| phone.tick(id));
        phone.let_go(chosen.unwrap_or_default());
        if let Some(whole) = whole {
            self.whole_read(whole, cx);
        }
        self.next_read(cx);
        cx.notify();
    }

    /// The whole of a snapshot is read: its fields go under its prose, and
    /// it can be restored.
    fn whole_read(&mut self, whole: api::PreviewOut, cx: &mut Context<Self>) {
        let Some(phone) = &mut self.phone else { return };
        if let Some(version) = phone.versions.get(&whole.point.id) {
            let had = version.facts.borrow().is_some();
            *version.facts.borrow_mut() = Some(preview_facts(&whole, &self.strings));
            if let (Content::Drawn(drawn), false) = (&version.content, had) {
                let last = drawn.last;
                drawn.editor.update(cx, |e, cx| e.slots_changed(last, cx));
            }
        }
        if self.selected.as_ref() == Some(&whole.point.id) {
            self.preview = Some(whole);
        }
    }

    /// 「恢复…」: asks first.
    pub(super) fn ask(&mut self, cx: &mut Context<Self>) {
        let settled = self.shown().is_some() && self.shown() == self.chosen();
        if self.busy || !settled {
            return;
        }
        self.error = None;
        self.confirming = true;
        self.next_read(cx);
        cx.notify();
    }

    pub(super) fn dont(&mut self, cx: &mut Context<Self>) {
        if !self.busy {
            self.confirming = false;
            cx.notify();
        }
    }

    /// A restore was refused: what it is asked with is read afresh, and the
    /// author asks again.
    pub(super) fn refused(&mut self, cx: &mut Context<Self>) {
        if let Some(phone) = &mut self.phone {
            phone.guarding = None;
            self.preview = None;
            if phone.left {
                cx.emit(HistoryEvent::Close);
            }
        }
    }

    fn is_slid(&self) -> bool {
        self.phone.as_ref().is_some_and(|p| p.finger.is_some())
    }

    fn strip(&self, width: f32) -> Strip {
        let phone = self.phone.as_ref();
        Strip::new(
            phone.map_or(0, |p| p.ticks.len()),
            width - 2.0 * PAD,
            phone.map_or(0.0, |p| p.scroll),
        )
    }

    /// The finger at `x` of the ticks, or lifted.
    fn finger(&mut self, x: Option<f32>, width: f32, cx: &mut Context<Self>) {
        let strip = self.strip(width);
        let Some(phone) = &mut self.phone else { return };
        match x {
            Some(x) => {
                let now = anim::now();
                let at_an_end = |x: f32| strip.creep(x, 1.0) != 0.0;
                let resting = match phone.finger {
                    Some(f) if at_an_end(f.x) => f.resting,
                    _ => now,
                };
                phone.finger = Some(Finger {
                    x,
                    resting,
                    moved: now,
                });
                if let Some(id) = strip.tick_at(x).map(|i| phone.ticks[i].id.clone()) {
                    self.choose(id, cx);
                }
            }
            None => {
                phone.finger = None;
                self.next_read(cx);
            }
        }
        cx.notify();
    }

    /// Draws in what lies past the end the finger rests at; whether it goes
    /// on.
    fn creep(&mut self, now: Instant, width: f32, cx: &mut Context<Self>) -> bool {
        let strip = self.strip(width);
        let Some(phone) = &mut self.phone else {
            return false;
        };
        let Some(finger) = &mut phone.finger else {
            return false;
        };
        if strip.creep(finger.x, 1.0) == 0.0 {
            return false;
        }
        let begins = finger.resting + REST;
        if now > begins {
            let dt = now.saturating_duration_since(finger.moved.max(begins));
            let by = strip.creep(finger.x, dt.as_secs_f32().min(0.05));
            finger.moved = now;
            let x = finger.x;
            phone.scroll = strip.scroll + by;
            let strip = self.strip(width);
            let phone = self.phone.as_ref().expect("a phone's page");
            if let Some(id) = strip.tick_at(x).map(|i| phone.ticks[i].id.clone()) {
                self.choose(id, cx);
            }
        }
        true
    }

    /// The version on the paper: the nearest to the finger that is ready,
    /// drawn, at the place the reader was in the one before it.
    fn turn(&mut self, foot: f32, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = self.selected.clone();
        let Some(phone) = &mut self.phone else { return };
        let Some(chosen) = chosen.and_then(|id| phone.tick(&id)) else {
            return;
        };
        let ready: Vec<bool> = phone.ticks.iter().map(|p| phone.ready(&p.id)).collect();
        let shown = phone.shown.as_ref().and_then(|id| phone.tick(id));
        let next = strip::nearest(&ready, chosen, shown);
        let turned = next != shown;
        if turned
            && phone.paged.replace(false)
            && let Some(Version {
                content: Content::Drawn(drawn),
                ..
            }) = phone.shown.as_ref().and_then(|id| phone.versions.get(id))
        {
            phone.place = Place::of(drawn.editor.read(cx));
        }
        let Some(next) = next else { return };
        let point = &phone.ticks[next];
        phone.shown = Some(point.id.clone());
        let theme = Theme::of(window, cx);
        let (mut style, block, settings) = dr_editor::resolved_prose_style(&theme, cx);
        style.gutter = px(INSET);
        style.max_width = px(4000.0);
        style.typewriter = None;
        // Its scrollbar's thumb, and nothing else: a phone has none.
        style.muted = transparent_black();
        let links = phone
            .links
            .get_or_insert_with(|| {
                Rc::new(DriftingExtension::new(Some(
                    Box::new(dr_editor::v3::LinkTargets {
                        workspace: self.lib.clone(),
                        book: self.target.book.clone(),
                    }) as Box<dyn LinkTargets>,
                )))
            })
            .clone();
        links.set_appearance(settings.link_appearance());
        let Some(version) = phone.versions.get_mut(&point.id) else {
            return;
        };
        if let Content::Read(bodies) = &mut version.content {
            let last = bodies.len() - 1;
            let slots = Slots {
                title: point.title.clone().into(),
                mark: phone.mark,
                names: bodies
                    .iter()
                    .map(|b| b.name.clone().map(Into::into))
                    .collect(),
                facts: version.facts.clone(),
                foot,
            };
            let mut embeds = Vec::new();
            let chapters = std::mem::take(bodies)
                .into_iter()
                .map(|body| {
                    embeds.push(body.embeds);
                    Chapter {
                        title: SharedString::default(),
                        doc: body.doc,
                    }
                })
                .collect();
            let first = style.clone();
            let editor = cx.new(|cx| {
                let options = gpui_prose::EditorOptions {
                    cursor_blink: None,
                    ..dr_editor::editor_options()
                };
                let mut e =
                    ProseEditor::with_options(Book::new(chapters), first, options, window, cx);
                e.set_extension(links);
                e.set_slots(Some(Rc::new(slots)), cx);
                e.set_embed_views(Some(Rc::new(Embeds(embeds))), cx);
                e
            });
            version.content = Content::Drawn(Box::new(Drawn {
                editor,
                style: style.clone(),
                last,
            }));
        }
        if let Content::Drawn(drawn) = &mut version.content {
            let restyled = drawn.style != style;
            drawn.style = style.clone();
            drawn.editor.update(cx, |e, cx| {
                if restyled {
                    e.set_style(style, cx);
                }
                e.set_block_style(block, cx);
                e.set_reduce_motion(theme.reduce_motion, cx);
            });
            if turned {
                phone.place.put(drawn.editor.read(cx));
            }
        }
    }

    /// When a snapshot is from: 「今天 10:21」.
    fn when(&self, point: &api::Point) -> SharedString {
        let day = strip::day_of(&Local, point.ts, model::now_ms());
        let clock = strip::clock(&Local, point.ts);
        format!("{} {clock}", self.day(day)).into()
    }

    fn day(&self, day: Day) -> SharedString {
        match day {
            Day::Today => self
                .strings
                .t(keys::project_picker::heat::TODAY)
                .to_owned()
                .into(),
            Day::Yesterday => self.strings.t(keys::phone::YESTERDAY).to_owned().into(),
            Day::Date(date) => date.into(),
        }
    }

    pub(super) fn render_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let width = f32::from(window.viewport_size().width);
        let edge = touch::edge(cx).max(12.0) + 8.0;
        let foot = FADE + 24.0 + 10.0 + TICKS + 14.0 + 48.0 + edge;
        if self.creep(anim::now(), width, cx) {
            window.request_animation_frame();
        }
        self.turn(foot, window, cx);
        let entity = cx.entity();
        let empty = self.points.as_ref().is_some_and(Vec::is_empty);
        let body = div()
            .relative()
            .size_full()
            .child(self.paper(foot, window, cx))
            .when(empty && !self.busy, |el| {
                el.child(
                    div()
                        .debug_selector(|| "entry-history-empty".into())
                        .absolute()
                        .inset_0()
                        .pb(px(80.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .type_px(s.emphasis, s.line_body)
                        .text_color(p.ink(4).solid())
                        .child(self.strings.t(keys::entry_snapshot::EMPTY).to_owned()),
                )
            })
            .children(self.foot(edge, width, window, cx));
        let save = entity.clone();
        let page = touch::Page::new(
            "entry-history-page",
            self.strings.t(keys::snapshot_history::TITLE).to_owned(),
            self.strings.t(keys::shell_ui::BACK_PLAIN).to_owned(),
            move |_, cx| entity.update(cx, |d, cx| d.close(cx)),
        )
        .paper()
        .act(
            Button::new(
                "entry-history-save",
                self.strings.t(keys::entry_snapshot::SAVE).to_owned(),
            )
            .text()
            .disabled(self.busy)
            .on_click(move |_, _, cx| save.update(cx, |d, cx| d.save(cx))),
        )
        .render(body, window, cx);
        div()
            .absolute()
            .inset_0()
            .child(page)
            .children(self.confirm(window, cx))
            .into_any_element()
    }

    /// The version itself.
    fn paper(&self, foot: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let Some(phone) = &self.phone else {
            return div().into_any_element();
        };
        let shown = phone
            .shown
            .as_ref()
            .and_then(|id| Some((phone.tick(id)?, phone.versions.get(id)?)));
        let Some((at, version)) = shown else {
            let first = self.busy || phone.reading.is_some();
            return div()
                .size_full()
                .flex()
                .justify_center()
                .pt(px(120.0))
                .when(first, |el| el.child(Loading::new("entry-history-loading")))
                .into_any_element();
        };
        let text = match &version.content {
            Content::Drawn(drawn) => ProseEditor::element(&drawn.editor, cx).into_any_element(),
            Content::Read(_) => div().into_any_element(),
            Content::Bare => {
                let title = phone.ticks[at].title.clone().into();
                scroll_y("entry-history-fields")
                    .size_full()
                    .child(title_row(title, phone.mark, window, cx))
                    .child(facts(&version.facts.borrow(), &theme))
                    .child(div().h(px(foot)))
                    .into_any_element()
            }
            Content::Failed(error) => div()
                .debug_selector(|| "entry-history-failed".into())
                .px(px(INSET))
                .pt(px(24.0))
                .type_px(s.secondary, s.line_body)
                .text_color(p.danger.solid())
                .child(error.clone())
                .into_any_element(),
        };
        let paged = phone.paged.clone();
        div()
            .absolute()
            .inset_0()
            .child(text)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(FADE_HEAD))
                    .bg(linear_gradient(
                        180.0,
                        linear_color_stop(p.page.solid(), 0.0),
                        linear_color_stop(p.page.alpha(0.0), 1.0),
                    )),
            )
            // It is read, not written: no caret and no keyboard for a tap;
            // a finger still turns it.
            .child(
                div()
                    .id("entry-history-paper")
                    .debug_selector(|| "entry-history-paper".into())
                    .absolute()
                    .inset_0()
                    .block_mouse_except_scroll()
                    .child(
                        canvas(
                            |bounds, _, _| bounds,
                            move |_, bounds, window, _| {
                                window.on_mouse_event(move |e: &ScrollEvent, phase, _, _| {
                                    if phase == DispatchPhase::Capture
                                        && bounds.contains(&e.position)
                                        && touch::pan_delta(e).y != px(0.0)
                                    {
                                        paged.set(true);
                                    }
                                });
                            },
                        )
                        .size_full(),
                    ),
            )
            .into_any_element()
    }

    /// When the version is from, its ticks, and 「恢复…」.
    fn foot(
        &self,
        edge: f32,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let phone = self.phone.as_ref()?;
        let chosen = self.selected.as_deref().and_then(|id| phone.tick(id))?;
        let point = &phone.ticks[chosen];
        let settled = phone.shown.as_deref() == self.selected.as_deref();
        let version = phone.versions.get(&point.id);
        let words = version
            .filter(|v| settled && v.words > 0)
            .map(|v| dr_i18n::number::grouped(v.words, self.strings.locale()))
            .map(|n| {
                self.strings
                    .fmt(keys::shell_ui::WORDS_SHORT, &[("count", &n)])
            });
        let failed = matches!(version, Some(v) if matches!(v.content, Content::Failed(_)));
        let ask = cx.entity();
        let ground = p.page;
        Some(
            div()
                .id("entry-history-foot")
                .debug_selector(|| "entry-history-foot".into())
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .child(div().h(px(FADE)).bg(linear_gradient(
                    180.0,
                    linear_color_stop(ground.alpha(0.0), 0.0),
                    linear_color_stop(ground.solid(), 0.88),
                )))
                .child(
                    div()
                        .relative()
                        .occlude()
                        .bg(ground.solid())
                        .px(px(PAD))
                        .pb(px(edge))
                        .child(
                            div()
                                .debug_selector(|| "entry-history-now".into())
                                .h(px(24.0))
                                .mb(px(10.0))
                                .flex()
                                .items_baseline()
                                .justify_between()
                                .child(
                                    div()
                                        .weight(weight::MEDIUM)
                                        .type_px(s.emphasis, s.line_body)
                                        .tabular_nums()
                                        .text_color(p.ink(1).solid())
                                        .child(self.when(point)),
                                )
                                .children(words.map(|words| {
                                    div()
                                        .type_px(s.secondary, s.line_body)
                                        .tabular_nums()
                                        .text_color(p.ink(3).solid())
                                        .child(words)
                                })),
                        )
                        .child(self.ticks(chosen, width, p, cx))
                        .children(self.error.as_ref().map(|error| {
                            div()
                                .debug_selector(|| "entry-history-error".into())
                                .pb(px(10.0))
                                .type_px(s.secondary, s.line_body)
                                .text_color(p.danger.solid())
                                .child(error.clone())
                        }))
                        .child(
                            Button::new(
                                "entry-history-restore",
                                self.strings.t(keys::snapshot_history::RESTORE).to_owned(),
                            )
                            .primary()
                            .full_width()
                            .disabled(self.busy || failed)
                            .on_click(move |_, _, cx| ask.update(cx, |d, cx| d.ask(cx))),
                        )
                        .child(touch::pans_sideways())
                        .child(touch::fixed()),
                )
                .into_any_element(),
        )
    }

    fn ticks(
        &self,
        chosen: usize,
        width: f32,
        p: &'static Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let strip = self.strip(width);
        let phone = self.phone.as_ref();
        let starts = phone.map(|p| p.starts.clone()).unwrap_or_default();
        let now = model::now_ms();
        let days: Vec<(usize, SharedString)> = starts
            .iter()
            .filter_map(|&i| Some((i, phone?.ticks.get(i)?.ts)))
            .map(|(i, ts)| (i, self.day(strip::day_of(&Local, ts, now))))
            .collect();
        let entity = cx.entity();
        let asking = self.confirming;
        let (quiet, here, name) = (p.ink(5), p.ink(1), p.ink(4));
        div()
            .debug_selector(|| "entry-history-ticks".into())
            .h(px(TICKS))
            .mb(px(14.0))
            .child(
                canvas(
                    |bounds, _, _| bounds,
                    move |_, bounds: Bounds<Pixels>, window, cx| {
                        let left = f32::from(bounds.left());
                        let base = f32::from(bounds.bottom()) - TICKS_FOOT;
                        // Ticks thin out towards an end with more past it.
                        let (older, newer) = (strip.hidden() - strip.scroll, strip.scroll);
                        let shows = |x: f32| {
                            let near = |x: f32, more: f32| {
                                if more > 0.5 {
                                    (x / 28.0).clamp(0.0, 1.0)
                                } else {
                                    1.0
                                }
                            };
                            near(x, older) * near(strip.width - x, newer)
                        };
                        for i in 0..strip.n {
                            let x = strip.x(i);
                            let level = shows(x + strip.tick_width() / 2.0);
                            if x + strip.tick_width() < 0.0 || x > strip.width || level <= 0.0 {
                                continue;
                            }
                            let (tall, ink) = if i == chosen {
                                (TICK[2], here)
                            } else if starts.binary_search(&i).is_ok() {
                                (TICK[1], quiet)
                            } else {
                                (TICK[0], quiet)
                            };
                            let level = if i == chosen { 1.0 } else { level };
                            window.paint_quad(
                                fill(
                                    Bounds::new(
                                        point(px(left + x), px(base - tall)),
                                        size(px(strip.tick_width()), px(tall)),
                                    ),
                                    ink.alpha(level),
                                )
                                .corner_radii(px(1.0)),
                            );
                        }
                        let font = window.text_style().font();
                        let shaped: Vec<ShapedLine> = days
                            .iter()
                            .map(|(_, name_of)| {
                                let run = TextRun {
                                    len: name_of.len(),
                                    font: font.clone(),
                                    color: name.solid(),
                                    background_color: None,
                                    underline: None,
                                    strikethrough: None,
                                };
                                window.text_system().shape_line(
                                    name_of.clone(),
                                    px(12.0),
                                    &[run],
                                    None,
                                )
                            })
                            .collect();
                        let wanted: Vec<(f32, f32)> = days
                            .iter()
                            .zip(&shaped)
                            .map(|((i, _), line)| (strip.x(*i), f32::from(line.width)))
                            .collect();
                        let places = strip::labels(&wanted, strip.width + strip.scroll);
                        for ((line, x), (_, wide)) in shaped.iter().zip(places).zip(&wanted) {
                            let Some(x) = x else { continue };
                            // Whole, or not at all: a name is not cut.
                            if x < 0.0 || x + wide > strip.width + 0.5 {
                                continue;
                            }
                            let at = point(px(left + x), px(base + TICKS_FOOT - 14.0));
                            let _ = line.paint(at, px(14.0), TextAlign::Left, None, window, cx);
                        }
                        if asking {
                            return;
                        }
                        // From a little above the ticks down to the names.
                        let zone = Bounds::from_corners(
                            point(bounds.left() - px(PAD), bounds.top() - px(8.0)),
                            point(bounds.right() + px(PAD), bounds.bottom() + px(6.0)),
                        );
                        let slid = entity.clone();
                        window.on_mouse_event(move |e: &TouchDragEvent, phase, window, cx| {
                            if phase != DispatchPhase::Bubble {
                                return;
                            }
                            if e.phase == TouchPhase::Started {
                                if !zone.contains(&e.start_position) {
                                    return;
                                }
                                window.prevent_default();
                            } else if !slid.read(cx).is_slid() {
                                return;
                            }
                            // Every step of it is the ticks' alone: the
                            // paper's own edge lies under this page.
                            cx.stop_propagation();
                            let x = match e.phase {
                                TouchPhase::Started | TouchPhase::Moved => {
                                    Some(f32::from(e.position.x) - left)
                                }
                                TouchPhase::Ended | TouchPhase::Cancelled => None,
                            };
                            slid.update(cx, |d, cx| d.finger(x, width, cx));
                        });
                        // A finger that comes down while the paper coasts
                        // stops it, and is a pan from then on.
                        let panned = entity.clone();
                        window.on_mouse_event(move |e: &ScrollEvent, phase, _, cx| {
                            if phase != DispatchPhase::Bubble
                                || e.source != ScrollSource::Touch
                                || !zone.contains(&e.position)
                            {
                                return;
                            }
                            cx.stop_propagation();
                            panned.update(cx, |d, cx| d.panned(e, left, width, cx));
                        });
                    },
                )
                .size_full(),
            )
            .into_any_element()
    }

    fn panned(&mut self, e: &ScrollEvent, left: f32, width: f32, cx: &mut Context<Self>) {
        let by = f32::from(touch::pan_delta(e).x);
        let from = match (&self.phone, e.touch_phase) {
            (Some(phone), TouchPhase::Moved) => phone.finger.map(|f| f.x),
            (_, TouchPhase::Started) => Some(f32::from(e.position.x) - left),
            _ => None,
        };
        self.finger(from.map(|x| x + by), width, cx);
    }

    /// The card that asks before anything is restored.
    fn confirm(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.confirming {
            return None;
        }
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let chosen = self.selected.as_ref()?;
        let phone = self.phone.as_ref()?;
        let point = &phone.ticks[phone.tick(chosen)?];
        let guarded = self.preview.as_ref().is_some_and(|w| &w.point.id == chosen);
        let (cancel, restore, veil) = (cx.entity(), cx.entity(), cx.entity());
        let content = div()
            .p(px(18.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .weight(weight::MEDIUM)
                    .type_px(s.emphasis, s.line_body)
                    .tabular_nums()
                    .text_color(p.ink(1).solid())
                    .child(self.when(point)),
            )
            .child(
                div()
                    .type_px(s.secondary, s.line_body)
                    .text_color(p.ink(2).solid())
                    .child(
                        self.strings
                            .t(keys::snapshot_history::CONFIRM_RESTORE)
                            .to_owned(),
                    ),
            )
            .child(
                div()
                    .pt(px(14.0))
                    .flex()
                    .gap(px(10.0))
                    .child(
                        div().flex_1().child(
                            Button::new(
                                "entry-history-cancel",
                                self.strings.t(keys::common::CANCEL).to_owned(),
                            )
                            .full_width()
                            .disabled(self.busy)
                            .on_click(move |_, _, cx| cancel.update(cx, |d, cx| d.dont(cx))),
                        ),
                    )
                    .child(
                        div().flex_1().child(
                            Button::new(
                                "entry-history-confirm",
                                self.strings.t(keys::v5_files::RESTORE).to_owned(),
                            )
                            .primary()
                            .full_width()
                            .disabled(self.busy || !guarded)
                            .on_click(move |_, _, cx| restore.update(cx, |d, cx| d.restore(cx))),
                        ),
                    ),
            );
        let close: touch::Close = Rc::new(move |_, cx| veil.update(cx, |d, cx| d.dont(cx)));
        Some(touch::sheet(
            "entry-history-confirm-sheet",
            content,
            close,
            window,
            cx,
        ))
    }
}

/// The title, as the paper has it: its mark, then the name.
fn title_row(
    title: SharedString,
    mark: Option<(sand::Kind, Option<Rgb>)>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let p = theme.palette;
    // It grows with the interface's text, as the paper's does.
    let more = theme.scale.body - TypeScale::STANDARD.touch().body;
    let (size, line) = (TITLE.0 + more, TITLE.1 + more);
    div()
        .debug_selector(|| "entry-history-title".into())
        .px(px(INSET))
        .pt(px(10.0))
        .pb(px(14.0))
        .flex()
        .gap(px(MARK_GAP))
        .children(mark.map(|(kind, color)| {
            // It stands: every version has its own title, and a mark that
            // arrived with each would flicker under the finger.
            let look = MarkLook {
                kind,
                color,
                hollow: false,
                level: 1.0,
                stretch: (1.0, 1.0),
            };
            div().flex_none().pt(px((line - MARK) / 2.0)).child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        paint_kind_mark(bounds, MARK / MARK_SLOT, look, p, window, cx)
                    },
                )
                .size(px(MARK)),
            )
        }))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_role(Role::Structure)
                .weight(weight::MEDIUM)
                .type_px(size, line)
                .text_color(p.ink(1).solid())
                .child(title),
        )
        .into_any_element()
}

/// The fields and what else the entry had, each under its name.
fn facts(facts: &Option<Vec<(String, PreviewValue)>>, theme: &Theme) -> Div {
    let (p, s) = (theme.palette, theme.scale);
    let rows = facts.iter().flatten().map(|(name, value)| {
        let value = match value {
            PreviewValue::Text(text) => div().child(text.clone()),
            PreviewValue::Bool(true) => div()
                .h(px(s.line_body))
                .flex()
                .items_center()
                .child(sand::icon(Icon::Check, 14.0, p.ink(2).solid())),
            PreviewValue::Bool(false) => div().text_color(p.ink(4).solid()).child("—"),
        };
        div()
            .child(
                div()
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.ink(3).solid())
                    .child(name.clone()),
            )
            .child(
                value
                    .type_px(s.body, s.line_body)
                    .text_color(p.ink(1).solid()),
            )
    });
    div()
        .debug_selector(|| "entry-history-facts".into())
        .px(px(INSET))
        .flex()
        .flex_col()
        .gap(px(14.0))
        .children(rows)
}

/// What stands around the old prose: the title over it, a second prose's
/// name over that, the fields under the last.
struct Slots {
    title: SharedString,
    mark: Option<(sand::Kind, Option<Rgb>)>,
    names: Vec<Option<SharedString>>,
    facts: Facts,
    foot: f32,
}

impl ChapterSlots for Slots {
    fn head(&self, chapter: usize, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let name = self.names.get(chapter).cloned().flatten().map(|name| {
            div()
                .px(px(INSET))
                .pt(px(if chapter == 0 { 0.0 } else { 18.0 }))
                .pb(px(8.0))
                .type_px(s.caption, s.line_caption)
                .text_color(p.ink(3).solid())
                .child(name)
        });
        let title = (chapter == 0).then(|| title_row(self.title.clone(), self.mark, window, cx));
        Some(div().children(title).children(name).into_any_element())
    }

    fn end(&self, chapter: usize, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        if chapter + 1 < self.names.len() {
            return None;
        }
        let theme = Theme::of(window, cx);
        let under = self.facts.borrow();
        let any = under.as_ref().is_some_and(|f| !f.is_empty());
        Some(
            div()
                .pb(px(self.foot))
                .when(any, |el| el.pt(px(20.0)).child(facts(&under, &theme)))
                .into_any_element(),
        )
    }

    fn head_estimate(&self, chapter: usize) -> f32 {
        if chapter == 0 { 58.0 } else { 46.0 }
    }

    fn end_estimate(&self, _: usize) -> f32 {
        self.foot
    }
}

/// The tables and pictures of an old prose, to look at.
struct Embeds(Vec<HashMap<String, Embed>>);

impl EmbedViews for Embeds {
    fn view(
        &self,
        chapter: usize,
        id: &str,
        _: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        Some(match self.0.get(chapter)?.get(id)? {
            Embed::Table { header, rows } => {
                let line = p.rule.solid();
                div()
                    .debug_selector(|| "entry-history-table".into())
                    .w_full()
                    .border_t(px(HAIRLINE))
                    .border_l(px(HAIRLINE))
                    .border_color(line)
                    .children(rows.iter().enumerate().map(|(i, row)| {
                        div().flex().children(row.iter().map(|cell| {
                            div()
                                .flex_1()
                                .min_w_0()
                                .px(px(8.0))
                                .py(px(6.0))
                                .border_r(px(HAIRLINE))
                                .border_b(px(HAIRLINE))
                                .border_color(line)
                                .font_role(Role::Prose)
                                .type_px(s.secondary, s.line_body)
                                .when(*header && i == 0, |el| el.weight(weight::MEDIUM))
                                .text_color(p.ink(1).solid())
                                .child(cell.clone())
                        }))
                    }))
                    .into_any_element()
            }
            // As wide and on the side the paper has it.
            Embed::Picture { path, shape, look } => {
                let wide = |d: Div| match look.size {
                    Some(EmbedSize::Small) => d.w(relative(0.36)),
                    Some(EmbedSize::Full) => d.w_full(),
                    _ => d.w(relative(0.64)),
                };
                let picture = match path.clone() {
                    // `img` is as tall as the file unless its width is in
                    // pixels: the box has the shape, and the picture fills it.
                    Some(path) => {
                        let picture = img(path)
                            .rounded(px(radius::SM))
                            .object_fit(ObjectFit::Contain);
                        match *shape {
                            Some(shape) => div()
                                .w_full()
                                .aspect_ratio(shape)
                                .max_h(px(PICTURE))
                                .child(picture.size_full())
                                .into_any_element(),
                            None => picture.w_full().max_h(px(PICTURE)).into_any_element(),
                        }
                    }
                    None => div()
                        .h(px(120.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(radius::SM))
                        .border(px(HAIRLINE))
                        .border_color(p.hairline())
                        .child(sand::icon(Icon::Image, 20.0, p.ink(4).solid()))
                        .into_any_element(),
                };
                let caption = (!look.caption.is_empty()).then(|| {
                    wide(div())
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.ink(3).solid())
                        .map(|d| match look.align {
                            Some(EmbedAlign::Left) => d.text_left(),
                            Some(EmbedAlign::Right) => d.text_right(),
                            _ => d.text_center(),
                        })
                        .child(look.caption.clone())
                });
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .map(|d| match look.align {
                        Some(EmbedAlign::Left) => d.items_start(),
                        Some(EmbedAlign::Right) => d.items_end(),
                        _ => d.items_center(),
                    })
                    .gap(px(6.0))
                    .child(
                        wide(div())
                            .debug_selector(|| "entry-history-picture".into())
                            .child(picture),
                    )
                    .children(caption)
                    .into_any_element()
            }
            Embed::File(name) => div()
                .debug_selector(|| "entry-history-file".into())
                .w_full()
                .flex()
                .items_center()
                .gap(px(10.0))
                .px(px(12.0))
                .py(px(10.0))
                .rounded(px(radius::SM))
                .border(px(HAIRLINE))
                .border_color(p.hairline())
                .child(sand::icon(Icon::FileText, 18.0, p.ink(3).solid()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .type_px(s.secondary, s.line_body)
                        .text_color(p.ink(1).solid())
                        .child(name.clone()),
                )
                .into_any_element(),
        })
    }
}
