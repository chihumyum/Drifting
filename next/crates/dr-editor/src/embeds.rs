//! A material note's embeds (M19's note profile): tables and materials
//! drawn in their embed paragraphs through gpui-prose's
//! [`EmbedViews`](gpui_prose::EmbedViews).
//!
//! [`NoteHost`] is what they share with the note's view: the workspace, the
//! note's session (their commits land on the note's one undo stack), the
//! body editor (they fold their commits into its history and hand the
//! caret back to it) and the body's look. [`NoteEmbeds`] keeps one view per
//! embed: a [`TableView`] or a [`MaterialBlock`], made when first drawn.
//!
//! Inserting embeds ([`insert_table`], [`insert_material`]): one commit
//! that puts the embed paragraph before an empty paragraph (the caret's own
//! when it is empty, else a new one after it), so text can always follow.
//!
//! Moving a file embed (2026-12-17 作者定, as the 0.1 note's draggable
//! images and PDFs): its picture or card dragged ([`EmbedDrag`]) and let go
//! between paragraphs of the same body ([`move_embed_to_gap`]), one commit
//! and one undo step; its look, caption and comments stay with it. Tables
//! are not dragged (as in 0.1), nor is a file into another chapter.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use dr_doc::prose::{BorrowedProse, EmbedKind, EmbedView, FileEmbedLook};
use dr_model::id::{AssetFolderId, AssetId, EmbedId};
use dr_model::kind::AssetKind;
use dr_store::DocHandle;
use dr_workspace::{ProseSession, Workspace};
use gpui::{AnyElement, App, AppContext, Entity, IntoElement, WeakEntity, Window};
use gpui_prose::{EmbedViews, ProseEditor, ProseExtension, ProseStyle};

use crate::material::MaterialBlock;
use crate::table::TableView;

/// Cached asset metadata from `book:<id>` so multiple embeds in one prose
/// document never run per-block `asset.get` queries, and folder-trashed files
/// match `prose.shape`'s `missing_embeds` (`v5-tracks.md` §T5).
#[derive(Clone, Debug)]
pub(crate) struct BookAssetRecord {
    pub name: String,
    pub kind: String,
    pub live: bool,
    pub self_trashed: bool,
    pub trashed_folders: Vec<String>,
}

/// What a note's embeds tell its view.
#[derive(Clone, Debug, PartialEq)]
pub enum NoteEvent {
    /// The author changed an embed (a cell, a row).
    Edited,
    /// Open material `id` (an embed's click).
    OpenMaterial(String),
    /// Open the comment composer on embedded file `embed` (`asset`) at `at`.
    CommentEmbed {
        embed: String,
        asset: String,
        at: gpui::Point<gpui::Pixels>,
    },
    /// Open the asset viewer in region-drawing mode for embedded file `embed` (`asset`).
    FrameEmbed {
        embed: String,
        asset: String,
    },
    /// The author typed in a cell ([`gpui_prose::AuthorTyped`]).
    Typed,
    OpenLinkV3(dr_model::v3::EntityLinkV3),
}

/// How embeds report to the note's view.
pub(crate) type Notify = Rc<dyn Fn(NoteEvent, &mut App)>;

/// A file embed being dragged to another place in its body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmbedDrag {
    /// The prose document it is in.
    pub doc: String,
    pub embed: EmbedId,
    /// The file's name, on the drag's label.
    pub label: gpui::SharedString,
}

impl gpui::Render for EmbedDrag {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        use dr_ui::fonts::Role;
        use dr_ui::style::DrStyled as _;
        use dr_ui::tokens::{radius, surface};
        use gpui::{ParentElement as _, Styled as _, px};
        let theme = dr_ui::theme::Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        gpui::div()
            .px(px(10.0))
            .py(px(4.0))
            .rounded(px(radius::SM))
            .bg(p.page.solid())
            .border(px(surface::HAIRLINE))
            .border_color(p.hairline())
            .font_role(Role::Ui)
            .type_px(s.secondary, s.line_body)
            .text_color(p.ink(1).solid())
            .child(self.label.clone())
    }
}

/// Moves file embed `id` of `embeds`' body into paragraph gap `line_ix`
/// (`0..=visible_lines`, as [`insert_material_before_line`]), one commit and
/// one undo step. Returns whether it moved: not into the gap it is in, and
/// never a table.
pub fn move_embed_to_gap(embeds: &NoteEmbeds, id: &EmbedId, line_ix: usize, cx: &mut App) -> bool {
    let host = &embeds.host;
    let embed = id.clone();
    let written = host.session.edit_shown(move |txn| {
        let view = txn.view();
        let paras: Vec<_> = view.paragraphs().collect();
        let Some(from) = paras.iter().position(|p| p.embed() == Some(&embed)) else {
            return Ok(false);
        };
        let Some(EmbedView::Asset {
            asset: Some(asset), ..
        }) = view.embed(&embed)
        else {
            return Ok(false);
        };
        // After the last paragraph, when that one is empty, is before it.
        let target = if line_ix == paras.len() && paras.last().is_some_and(|p| p.is_empty()) {
            line_ix - 1
        } else {
            line_ix
        };
        if target == from || target == from + 1 || line_ix > paras.len() {
            return Ok(false);
        }
        // Where it goes, as the text is now (`insert_material_before_line`).
        let (split, at) = if line_ix < paras.len() {
            (None, paras[line_ix].range.start)
        } else {
            let last = &paras[paras.len() - 1];
            if last.is_empty() {
                (None, last.range.start)
            } else {
                (Some(last.range.end), last.range.end + 1)
            }
        };
        // Its paragraph goes: the placeholder and its line break, or, as the
        // last paragraph, the line break before it.
        let start = paras[from].range.start;
        let gone = if from + 1 == paras.len() && from > 0 {
            start - 1..start + 1
        } else {
            start..start + 2
        };
        let shift = |x: usize| if x >= gone.end { x - gone.len() } else { x };
        txn.delete(gone.clone())?;
        if let Some(split) = split {
            txn.split(shift(split))?;
        }
        txn.insert_embed(shift(at), &embed, &EmbedKind::Asset(asset))?;
        Ok(true)
    });
    match written {
        Ok(true) => {}
        Ok(false) => return false,
        Err(e) => {
            log::error!("dr-editor: moving a file embed failed: {e}");
            return false;
        }
    }
    let Some(body) = host.body.upgrade() else {
        return true;
    };
    let chapter = host.chapter;
    body.update(cx, |e, cx| {
        e.refresh_chapter(chapter, cx);
        e.record_host_items(chapter, 1, true);
    });
    host.edited(cx);
    true
}

pub(crate) type BookAssetCache = Rc<RefCell<Option<HashMap<String, BookAssetRecord>>>>;

/// What a note's embeds share with its view.
pub struct NoteHost {
    pub(crate) ws: Workspace,
    pub(crate) book: String,
    pub(crate) doc_id: String,
    pub(crate) session: Arc<ProseSession>,
    pub(crate) handle: DocHandle,
    pub(crate) body: WeakEntity<ProseEditor>,
    pub(crate) chapter: usize,
    /// The body's look (the cells take its colours and font).
    pub(crate) style: RefCell<ProseStyle>,
    pub(crate) extension: Rc<dyn ProseExtension>,
    pub(crate) notify: Notify,
}

impl NoteHost {
    pub(crate) fn edited(&self, cx: &mut App) {
        (self.notify)(NoteEvent::Edited, cx);
    }

    pub(crate) fn typed(&self, cx: &mut App) {
        (self.notify)(NoteEvent::Typed, cx);
    }

    pub(crate) fn open_material(&self, id: &str, cx: &mut App) {
        (self.notify)(NoteEvent::OpenMaterial(id.to_owned()), cx);
    }

    pub(crate) fn comment_embed(
        &self,
        embed: &str,
        asset: &str,
        at: gpui::Point<gpui::Pixels>,
        cx: &mut App,
    ) {
        (self.notify)(
            NoteEvent::CommentEmbed {
                embed: embed.to_owned(),
                asset: asset.to_owned(),
                at,
            },
            cx,
        );
    }

    pub(crate) fn frame_embed(&self, embed: &str, asset: &str, cx: &mut App) {
        (self.notify)(
            NoteEvent::FrameEmbed {
                embed: embed.to_owned(),
                asset: asset.to_owned(),
            },
            cx,
        );
    }

    /// The paragraph and first offset of embed `id` in the body.
    pub(crate) fn embed_line(&self, id: &str, cx: &App) -> Option<(usize, usize)> {
        let body = self.body.upgrade()?;
        let e = body.read(cx);
        let line = e.embed_line(self.chapter, id)?;
        Some((line, e.embed_at(self.chapter, line)?.1))
    }

    pub(crate) fn read_file_embed_look(&self, embed_id: &str) -> FileEmbedLook {
        let (Ok(doc_id), Ok(embed)) = (
            dr_model::DocId::parse(&self.doc_id),
            EmbedId::parse(embed_id),
        ) else {
            return FileEmbedLook::default();
        };
        self.handle
            .read(move |doc| {
                let prose = BorrowedProse::new(doc, &doc_id).ok()?;
                match prose.view().embed(&embed)? {
                    EmbedView::Asset { look, .. } => Some(look),
                    _ => None,
                }
            })
            .ok()
            .flatten()
            .unwrap_or_default()
    }
}

pub(crate) fn lookup_asset_record(
    host: &NoteHost,
    cache: &BookAssetCache,
    id: &str,
) -> Option<BookAssetRecord> {
    if cache.borrow().is_none() {
        let map = crate::v3::read(&host.ws, &host.book, |v| {
            let live_ids: HashSet<String> =
                v.assets().into_iter().map(|a| a.id.to_string()).collect();
            let raw_folders: HashMap<AssetFolderId, dr_model::shared::AssetFolder> = v
                .asset_folders_raw()
                .into_iter()
                .map(|f| (f.id.clone(), f))
                .collect();
            let mut out = HashMap::new();
            for a in v.assets_raw() {
                let live = live_ids.contains(a.id.as_str());
                let mut trashed_folders = Vec::new();
                let mut cur = a.folder.clone();
                let mut visited = HashSet::new();
                while let Some(fid) = cur {
                    if !visited.insert(fid.clone()) {
                        break;
                    }
                    if let Some(f) = raw_folders.get(&fid) {
                        if f.is_trashed() {
                            trashed_folders.push(f.id.to_string());
                        }
                        cur = f.parent.clone();
                    } else {
                        break;
                    }
                }
                trashed_folders.reverse();
                out.insert(
                    a.id.to_string(),
                    BookAssetRecord {
                        name: a.name.clone(),
                        kind: match a.kind {
                            AssetKind::Pdf => "pdf".into(),
                            _ => "image".into(),
                        },
                        live,
                        self_trashed: a.is_trashed(),
                        trashed_folders,
                    },
                );
            }
            out
        })
        .unwrap_or_default();
        *cache.borrow_mut() = Some(map);
    }
    cache.borrow().as_ref().and_then(|m| m.get(id).cloned())
}

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    Table,
    Material(Option<AssetId>),
}

/// A table cell and where the caret is in it ([`NoteEmbeds::focused_cell`]).
pub(crate) struct FocusedCell {
    embed: String,
    row: usize,
    col: usize,
    offset: usize,
}

/// The views of one note's embeds.
pub struct NoteEmbeds {
    host: Rc<NoteHost>,
    book_assets: BookAssetCache,
    kinds: RefCell<HashMap<String, Kind>>,
    tables: RefCell<HashMap<String, Entity<TableView>>>,
    materials: RefCell<HashMap<String, Entity<MaterialBlock>>>,
    /// Pasted files on their way in.
    pub(crate) landings: Rc<crate::prose_files::Landings>,
}

impl NoteEmbeds {
    /// The prose document these embeds are in.
    pub fn doc_id(&self) -> &str {
        &self.host.doc_id
    }

    pub(crate) fn new(host: Rc<NoteHost>) -> NoteEmbeds {
        NoteEmbeds {
            host,
            book_assets: Rc::new(RefCell::new(None)),
            kinds: RefCell::default(),
            tables: RefCell::default(),
            materials: RefCell::default(),
            landings: Rc::default(),
        }
    }

    pub fn host(&self) -> &Rc<NoteHost> {
        &self.host
    }

    fn kind(&self, id: &str) -> Option<Kind> {
        if let Some(kind) = self.kinds.borrow().get(id) {
            return Some(kind.clone());
        }
        let (doc_id, embed) = (
            dr_model::DocId::parse(&self.host.doc_id).ok()?,
            EmbedId::parse(id).ok()?,
        );
        let kind = self
            .host
            .handle
            .read(move |doc| {
                let prose = BorrowedProse::new(doc, &doc_id).ok()?;
                match prose.view().embed(&embed)? {
                    EmbedView::Table { .. } => Some(Kind::Table),
                    EmbedView::Asset { asset, .. } => Some(Kind::Material(asset)),
                    EmbedView::Other { .. } => None,
                }
            })
            .ok()
            .flatten()?;
        self.kinds.borrow_mut().insert(id.to_owned(), kind.clone());
        Some(kind)
    }

    /// The table cell that has the keyboard.
    pub(crate) fn focused_cell(&self, window: &Window, cx: &App) -> Option<FocusedCell> {
        self.tables.borrow().iter().find_map(|(embed, table)| {
            let (row, col, offset) = table.read(cx).focused_at(window, cx)?;
            Some(FocusedCell {
                embed: embed.clone(),
                row,
                col,
                offset,
            })
        })
    }

    /// The keyboard to a cell as [`Self::focused_cell`] read it.
    pub(crate) fn focus_cell(&self, cell: &FocusedCell, window: &mut Window, cx: &mut App) {
        if let Some(table) = self.table(&cell.embed, cx) {
            table.update(cx, |t, cx| {
                t.focus_cell_at(cell.row, cell.col, cell.offset, window, cx)
            });
        }
    }

    /// The view of table `id` (made on first use).
    pub fn table(&self, id: &str, cx: &mut App) -> Option<Entity<TableView>> {
        if let Some(t) = self.tables.borrow().get(id) {
            return Some(t.clone());
        }
        if self.kind(id)? != Kind::Table {
            return None;
        }
        let view = TableView::open(self.host.clone(), EmbedId::parse(id).ok()?)?;
        let entity = cx.new(|_| view);
        self.tables
            .borrow_mut()
            .insert(id.to_owned(), entity.clone());
        Some(entity)
    }

    /// Table `id`'s cells as stored (plain text), row by row.
    pub fn table_cells(&self, id: &str) -> Option<Vec<Vec<String>>> {
        if self.kind(id)? != Kind::Table {
            return None;
        }
        let embed = id.to_owned();
        self.host
            .handle
            .read(move |doc| crate::table::read_cells(doc, &embed))
            .ok()
    }

    /// Table `id`'s cells and their inline marks, row by row.
    pub fn table_grid(
        &self,
        id: &str,
    ) -> Option<(Vec<Vec<String>>, crate::table::clip::GridMarks)> {
        if self.kind(id)? != Kind::Table {
            return None;
        }
        let embed = id.to_owned();
        self.host
            .handle
            .read(move |doc| crate::table::read_grid(doc, &embed))
            .ok()
    }

    /// Whether table `id` has a header row.
    pub fn table_header_row(&self, id: &str) -> bool {
        let embed = id.to_owned();
        self.host
            .handle
            .read(move |doc| crate::table::read_header_row(doc, &embed))
            .unwrap_or(false)
    }

    /// Embed `id` as it is copied with the text around it; `None` for a kind
    /// this version does not know and a file embed without its file.
    pub(crate) fn copied(&self, id: &str) -> Option<crate::clipboard::CopiedEmbed> {
        use crate::clipboard::CopiedEmbed;
        Some(match self.kind(id)? {
            Kind::Table => {
                let (cells, marks) = self.table_grid(id)?;
                CopiedEmbed::Table {
                    cells,
                    marks,
                    header: self.table_header_row(id),
                }
            }
            Kind::Material(asset) => {
                let asset = asset?;
                CopiedEmbed::File {
                    book: self.host.book.clone(),
                    name: crate::material::title_of(&self.host, &self.book_assets, asset.as_str())
                        .unwrap_or_default(),
                    look: self.host.read_file_embed_look(id),
                    asset,
                }
            }
        })
    }

    /// The view of embedded material `id`, once drawn.
    pub fn material_block(&self, id: &str) -> Option<Entity<MaterialBlock>> {
        self.materials.borrow().get(id).cloned()
    }

    /// The tables drawn so far.
    pub fn tables(&self) -> Vec<Entity<TableView>> {
        self.tables.borrow().values().cloned().collect()
    }

    fn material(&self, id: &str, material: Option<AssetId>, cx: &mut App) -> Entity<MaterialBlock> {
        if let Some(b) = self.materials.borrow().get(id) {
            return b.clone();
        }
        let entity = cx
            .new(|_| MaterialBlock::new(self.host.clone(), self.book_assets.clone(), id, material));
        self.materials
            .borrow_mut()
            .insert(id.to_owned(), entity.clone());
        entity
    }

    /// Commits made elsewhere (an undo, another device, an Agent): the
    /// tables catch up when drawn next; gone embeds' views are dropped.
    pub(crate) fn refresh(&self, cx: &mut App) {
        let present: Vec<String> = match self.host.body.upgrade() {
            Some(body) => {
                let e = body.read(cx);
                let doc = &e.book().chapters[self.host.chapter].doc;
                doc.lines()[..doc.visible_lines()]
                    .iter()
                    .filter_map(|l| l.embed().map(str::to_owned))
                    .collect()
            }
            None => return,
        };
        self.tables
            .borrow_mut()
            .retain(|id, _| present.contains(id));
        self.materials
            .borrow_mut()
            .retain(|id, _| present.contains(id));
        for table in self.tables() {
            table.update(cx, |t, cx| t.refresh(cx));
        }
        let blocks: Vec<_> = self.materials.borrow().values().cloned().collect();
        for block in blocks {
            block.update(cx, |b, cx| b.refresh_look(cx));
        }
    }

    /// The book changed: materials look their facts up again.
    pub(crate) fn book_changed(&self, cx: &mut App) {
        *self.book_assets.borrow_mut() = None;
        let blocks: Vec<_> = self.materials.borrow().values().cloned().collect();
        for block in blocks {
            block.update(cx, |b, cx| b.reload(cx));
        }
    }

    /// A file came or went: the materials without a picture look again.
    pub(crate) fn files_changed(&self, cx: &mut App) {
        let blocks: Vec<_> = self.materials.borrow().values().cloned().collect();
        for block in blocks {
            block.update(cx, |b, cx| {
                if b.waits_for_file() {
                    b.reload(cx);
                }
            });
        }
    }

    /// The body's look changed.
    pub(crate) fn restyle(&self, style: ProseStyle, cx: &mut App) {
        *self.host.style.borrow_mut() = style;
        for table in self.tables() {
            table.update(cx, |_, cx| cx.notify());
        }
    }
}

impl EmbedViews for NoteEmbeds {
    fn view(
        &self,
        _chapter: usize,
        id: &str,
        selected: bool,
        _window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        match self.kind(id)? {
            Kind::Table => {
                let table = self.table(id, cx)?;
                table.update(cx, |t, cx| {
                    if t.selected != selected {
                        t.selected = selected;
                        cx.notify();
                    }
                });
                Some(table.into_any_element())
            }
            Kind::Material(material) => {
                let block = self.material(id, material, cx);
                block.update(cx, |b, cx| {
                    if b.selected != selected {
                        b.selected = selected;
                        cx.notify();
                    }
                });
                Some(block.into_any_element())
            }
        }
    }

    fn enter(
        &self,
        _chapter: usize,
        id: &str,
        from_below: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let Some(table) = self.table(id, cx) else {
            return false;
        };
        table.update(cx, |t, cx| {
            let row = if from_below {
                t.rows().len().saturating_sub(1)
            } else {
                0
            };
            t.focus_cell(row, 0, from_below, window, cx);
        });
        true
    }

    fn texts(&self, _chapter: usize, id: &str) -> Vec<String> {
        self.table_cells(id)
            .into_iter()
            .flatten()
            .flatten()
            .collect()
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

/// Where a new embed goes for a caret at `offset` of `view`: before the
/// caret's paragraph when it is empty, else before a new empty paragraph
/// after it. Returns `(split at, embed at)`: split first if `Some`.
fn embed_place(view: &dr_doc::prose::ProseView<'_>, offset: usize) -> (Option<usize>, usize) {
    let start = view.paragraph_start(offset);
    let end = view.next_newline(start).unwrap_or(start);
    if end == start {
        (None, start)
    } else {
        (Some(end), end + 1)
    }
}

/// Inserts embed `kind` at the body caret (`offset`) in one commit, with
/// `fill` writing its contents; folds the commit into the body's history and
/// folds the new text into the body editor. Returns the new embed's id and
/// where the paragraph after it starts.
fn insert_embed(
    host: &NoteHost,
    offset: usize,
    kind: EmbedKind,
    fill: impl FnOnce(&dr_doc::prose::TableWriter) -> dr_doc::Result<()> + Send + 'static,
    cx: &mut App,
) -> Option<(EmbedId, usize)> {
    let id = EmbedId::new_v7();
    let embed = id.clone();
    let written = host.session.edit_shown(move |txn| {
        let (split, at) = embed_place(&txn.view(), offset);
        if let Some(at) = split {
            txn.split(at)?;
        }
        let w = txn.insert_embed(at, &embed, &kind)?;
        fill(&w)?;
        // The embed and its line break.
        Ok(at + 2)
    });
    let next = match written {
        Ok(next) => next,
        Err(e) => {
            log::error!("dr-editor: inserting an embed failed: {e}");
            return None;
        }
    };
    let body = host.body.upgrade()?;
    let chapter = host.chapter;
    body.update(cx, |e, cx| {
        e.refresh_chapter(chapter, cx);
        e.record_host_items(chapter, 1, true);
    });
    host.edited(cx);
    Some((id, next))
}

/// Inserts a table of `cells` (rows of cell texts; empty: 3 × 3) with
/// their `marks` (none: plain) at the body caret and puts the caret in its
/// first cell.
pub fn insert_table(
    embeds: &NoteEmbeds,
    offset: usize,
    cells: Vec<Vec<String>>,
    marks: crate::table::clip::GridMarks,
    window: &mut Window,
    cx: &mut App,
) -> Option<EmbedId> {
    insert_grid(embeds, offset, cells, marks, false, window, cx)
}

/// The slash menu's 表格: an empty 3 × 3 table whose first row is its
/// header row (as 0.1's `withHeaderRow`; 2026-12-17 作者定), the caret in
/// its first cell.
pub fn insert_new_table(
    embeds: &NoteEmbeds,
    offset: usize,
    window: &mut Window,
    cx: &mut App,
) -> Option<EmbedId> {
    insert_grid(embeds, offset, Vec::new(), Vec::new(), true, window, cx)
}

/// A table of `cells` (an empty 3 × 3 when there are none) with their
/// `marks`, its first row a header row when `header`, the caret in its
/// first cell.
pub(crate) fn insert_grid(
    embeds: &NoteEmbeds,
    offset: usize,
    cells: Vec<Vec<String>>,
    marks: crate::table::clip::GridMarks,
    header: bool,
    window: &mut Window,
    cx: &mut App,
) -> Option<EmbedId> {
    let cells = if cells.is_empty() {
        vec![vec![String::new(); 3]; 3]
    } else {
        cells
    };
    let (id, _) = insert_embed(
        &embeds.host,
        offset,
        EmbedKind::Table,
        move |w| {
            crate::table::write_grid(w, &cells, &marks)?;
            if header {
                w.set_header_row(true)?;
            }
            Ok(())
        },
        cx,
    )?;
    if let Some(table) = embeds.table(id.as_str(), cx) {
        table.update(cx, |t, cx| t.focus_cell(0, 0, false, window, cx));
    }
    Some(id)
}

/// Inserts asset `material` (an image or a PDF) at the body caret.
pub fn insert_material(
    embeds: &NoteEmbeds,
    offset: usize,
    material: AssetId,
    cx: &mut App,
) -> Option<EmbedId> {
    insert_material_at(embeds, offset, material, cx).map(|(id, _)| id)
}

/// [`insert_material`], and where the paragraph after it starts: the next
/// file goes there, and the caret, when it was at `offset`, so that what the
/// author writes next comes after the file.
pub(crate) fn insert_material_at(
    embeds: &NoteEmbeds,
    offset: usize,
    material: AssetId,
    cx: &mut App,
) -> Option<(EmbedId, usize)> {
    let host = &embeds.host;
    let body = host.body.upgrade()?;
    let chapter = host.chapter;
    let e = body.read(cx);
    let sel = e.selection();
    let caret_there = sel.chapter == chapter
        && e.composition().is_none()
        && match e.selected_embed() {
            Some(_) => sel.range().contains(&offset),
            None => sel.is_empty() && sel.head == offset,
        };
    let kind = EmbedKind::Asset(material);
    let (id, next) = insert_embed(host, offset, kind, |_| Ok(()), cx)?;
    if caret_there {
        body.update(cx, |e, cx| e.set_caret(chapter, next, cx));
    }
    Some((id, next))
}

/// Inserts asset `material` into paragraph gap `line_ix` (`0..=visible_lines`,
/// where `0` is before the first paragraph and `visible_lines` is after the last).
pub fn insert_material_before_line(
    embeds: &NoteEmbeds,
    line_ix: usize,
    material: AssetId,
    cx: &mut App,
) -> Option<EmbedId> {
    let host = &embeds.host;
    let id = EmbedId::new_v7();
    let embed = id.clone();
    let kind = EmbedKind::Asset(material);
    let written = host.session.edit_shown(move |txn| {
        let paras: Vec<_> = txn.view().paragraphs().collect();
        let (split, at) = if line_ix < paras.len() {
            (None, paras[line_ix].range.start)
        } else if let Some(last) = paras.last() {
            if last.is_empty() {
                (None, last.range.start)
            } else {
                (Some(last.range.end), last.range.end + 1)
            }
        } else {
            (None, 0)
        };
        if let Some(split_at) = split {
            txn.split(split_at)?;
        }
        txn.insert_embed(at, &embed, &kind).map(|_| ())
    });
    if let Err(e) = written {
        log::error!("dr-editor: inserting dropped file embed failed: {e}");
        return None;
    }
    let body = host.body.upgrade()?;
    let chapter = host.chapter;
    body.update(cx, |e, cx| {
        e.refresh_chapter(chapter, cx);
        e.record_host_items(chapter, 1, true);
    });
    host.edited(cx);
    Some(id)
}
