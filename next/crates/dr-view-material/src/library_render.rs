//! Rendering and hover cards for `LibraryPanel` and `LibraryHead`
//! (`v5-tracks.md` lines 393–399 & `files-proto.html` Group 1).

use std::collections::HashSet;
use std::rc::Rc;

use dr_i18n::keys;
use dr_shell::book::MaterialInfo;
use dr_shell::nav::{Open, Target as NavTarget};
use dr_shell::pages::UsageFlash;
use dr_shell::strings::tp;
use dr_shell::t;
use dr_ui::Theme;
use dr_ui::components::{
    Button, CardAction, CardBody, EmptyState, HoverCard, PanelIconButton, SHEET_MIN_WIDTH,
    SandCell, SectionHeader, Segmented, SheetResizeDrag, SideSheet, scroll_y, side_sheet_frame,
    side_sheet_header, with_side_sheet,
};
use dr_ui::fonts::{Role, weight};
use dr_ui::glass::{self, Kind as GlassKind, Mode, Spec, Tone};
use dr_ui::sand::{self, Icon, KindMark, SandFrame};
use dr_ui::style::DrStyled;
use dr_ui::tokens::{menu as m, radius, surface};
use dr_workspace::commands::asset::{AssetFolderInfo, AssetInfo};
use dr_workspace::dto::GroupInfo;
use gpui::{
    AnyElement, App, AppContext as _, ClickEvent, Context, DragMoveEvent, ElementId, Entity,
    ExternalPaths, InteractiveElement, IntoElement, MouseButton, ObjectFit, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, StyledImage as _, Subscription, Window,
    canvas, div, img, prelude::FluentBuilder, px,
};

use crate::card;
use crate::folders::{self, Entry, Tree};
use crate::library::{
    ClearSelection, DragGhost, KEY_CONTEXT, LibraryPanel, MasonryWidthPlan, MaterialDrag,
    PasteFiles, SelectAll, ViewMode, drag_selection, geom_is_settled, make_drag,
};
use crate::library_data::CurrentItem;
use crate::page::{MediaKind, MediaPage};
use crate::previews;

const MASONRY_MAX_COL_W: f32 = 220.0;
const MASONRY_TARGET_COL_W: f32 = 160.0;
const MASONRY_CARD_PAD: f32 = 6.0;
const MASONRY_FILE_PAD_TOP: f32 = 11.0;
const MASONRY_CARD_GAP: f32 = 5.0;

pub(crate) fn masonry_columns_and_width(list_width: f32, pad_x: f32, col_gap: f32) -> (usize, f32) {
    let avail = (list_width - pad_x * 2.0).max(160.0);
    let count = (avail / MASONRY_TARGET_COL_W).floor().clamp(2.0, 10.0) as usize;
    let raw_col_w = ((avail - col_gap * (count - 1) as f32) / count as f32).max(96.0);
    let col_w = raw_col_w.min(MASONRY_MAX_COL_W);
    (count, col_w)
}

/// The columns of a masonry `main_w` wide beside the side sheet, `full_w`
/// without it. The sheet costs it columns, not the cards their size
/// (2026-12-23 作者: they shrank though they had room; 「重排、换行之类的也行」);
/// what the columns leave over, the cards fill by growing, or by shrinking a
/// little into one more column where that is much the smaller change
/// (「如果和编辑区 margin 太大，可以允许一些大小调整来填满空白」).
pub(crate) fn masonry_columns_beside(
    main_w: f32,
    full_w: f32,
    pad_x: f32,
    col_gap: f32,
) -> (usize, f32) {
    let (count, card_w) = masonry_columns_and_width(full_w, pad_x, col_gap);
    let avail = (main_w - pad_x * 2.0).max(96.0);
    let fits = ((avail + col_gap + 0.01) / (card_w + col_gap)).floor() as usize;
    if full_w - main_w < 0.5 || fits >= count {
        return (count, card_w);
    }
    let fits = fits.max(1);
    let filling = |columns: usize| (avail - col_gap * (columns - 1) as f32) / columns as f32;
    let (grown, shrunk) = (filling(fits), filling(fits + 1));
    if (card_w - shrunk) * 2.0 < grown - card_w {
        (fits + 1, shrunk)
    } else {
        (fits, grown)
    }
}

pub(crate) fn masonry_pic_height(pic_w: f32, h_over_w: f32) -> f32 {
    let max_h = (pic_w * 2.4).min(360.0);
    (pic_w * h_over_w).clamp(52.0, max_h).round()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MasonryCardSpec {
    pub(crate) is_folder: bool,
    pub(crate) h_over_w: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MasonryCardRect {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) w: f32,
    pub(crate) h: f32,
    pub(crate) media_h: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MasonryLayout {
    pub(crate) total_h: f32,
    pub(crate) rects: Vec<MasonryCardRect>,
}

pub(crate) fn compute_masonry_layout(
    main_w: f32,
    full_w: f32,
    pad_x: f32,
    col_gap: f32,
    title_h: f32,
    sub_h: f32,
    specs: &[MasonryCardSpec],
) -> MasonryLayout {
    if specs.is_empty() {
        return MasonryLayout {
            total_h: 0.0,
            rects: Vec::new(),
        };
    }
    let (count, col_w) = masonry_columns_beside(main_w, full_w, pad_x, col_gap);
    let pic_w = (col_w - MASONRY_CARD_PAD * 2.0).max(76.0);
    let mut col_heights = vec![0.0_f32; count];
    let mut rects = Vec::with_capacity(specs.len());

    for spec in specs {
        let (media_h, card_h) = if spec.is_folder {
            let media_h = pic_w;
            let card_h = MASONRY_CARD_PAD + media_h + MASONRY_CARD_GAP + title_h + MASONRY_CARD_PAD;
            (media_h, card_h)
        } else {
            let media_h = masonry_pic_height(pic_w, spec.h_over_w);
            let card_h = MASONRY_FILE_PAD_TOP
                + media_h
                + MASONRY_CARD_GAP
                + title_h
                + MASONRY_CARD_GAP
                + sub_h
                + MASONRY_CARD_PAD;
            (media_h, card_h)
        };
        let (col_idx, col_y) = col_heights
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
            .expect("at least one masonry column");
        let y = if *col_y > 0.0 { *col_y + col_gap } else { 0.0 };
        let x = col_idx as f32 * (col_w + col_gap);
        rects.push(MasonryCardRect {
            x,
            y,
            w: col_w,
            h: card_h,
            media_h,
        });
        col_heights[col_idx] = y + card_h;
    }

    let total_h = col_heights.into_iter().fold(0.0_f32, f32::max);
    MasonryLayout { total_h, rects }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub(crate) fn interpolate_masonry_layout(
    narrow: &MasonryLayout,
    wide: &MasonryLayout,
    t: f32,
) -> MasonryLayout {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return narrow.clone();
    }
    if t >= 1.0 {
        return wide.clone();
    }
    debug_assert_eq!(narrow.rects.len(), wide.rects.len());
    let rects = narrow
        .rects
        .iter()
        .zip(&wide.rects)
        .map(|(a, b)| MasonryCardRect {
            x: lerp(a.x, b.x, t),
            y: lerp(a.y, b.y, t),
            w: lerp(a.w, b.w, t),
            h: lerp(a.h, b.h, t),
            media_h: lerp(a.media_h, b.media_h, t),
        })
        .collect();
    MasonryLayout {
        total_h: lerp(narrow.total_h, wide.total_h, t),
        rects,
    }
}

type RowAction = Rc<dyn Fn(&mut LibraryPanel, &mut Window, &mut Context<LibraryPanel>)>;

pub(crate) enum MasonryEntry<'a> {
    Folder(&'a GroupInfo, Vec<&'a MaterialInfo>, usize),
    File(&'a MaterialInfo, Option<SharedString>),
}

pub(crate) fn masonry_entries<'a>(
    tree: &Tree<'a>,
    folder: Option<&str>,
    expanded: bool,
) -> Vec<MasonryEntry<'a>> {
    if expanded {
        tree.all_materials_under(folder)
            .into_iter()
            .map(|m| MasonryEntry::File(m, None))
            .collect()
    } else {
        let mut items = Vec::new();
        for f in tree.children_of(folder) {
            let prev = tree.preview_materials(&f.id, 4);
            let cnt = tree.total(&f.id);
            items.push(MasonryEntry::Folder(f, prev, cnt));
        }
        for m in tree.materials_of(folder) {
            items.push(MasonryEntry::File(m, None));
        }
        items
    }
}

impl LibraryPanel {
    fn filled(&self, cx: &App) -> bool {
        self.is_filled(cx)
    }

    /// Nothing is left of the file on this disk to show.
    fn file_gone(&self, m: &MaterialInfo, cx: &App) -> bool {
        m.asset
            .as_deref()
            .is_some_and(|asset| previews::is_gone(asset, cx))
    }

    /// The line under a file's name in the list and on its card.
    pub fn subline_of(&self, m: &MaterialInfo, cx: &App) -> SharedString {
        let kind = card::kind_label(&m.kind, cx);
        if self.file_gone(m, cx) {
            return format!("{kind} · {}", t(cx, keys::v5_files::GONE)).into();
        }
        let n = self.usage_count(&m.id);
        if self.filled(cx) && n > 0 {
            let uses = self
                .usages_of(&m.id)
                .iter()
                .map(|u| format!("{} · {}", u.entry_title, u.module_name))
                .collect::<Vec<_>>()
                .join(" / ");
            format!("{kind} · {uses}").into()
        } else if n > 0 {
            let count = tp(cx, keys::v5_files::USAGE_COUNT, n as u64, &[("count", &n)]);
            format!("{kind} · {count}").into()
        } else {
            kind
        }
    }

    fn file_meta_line(&self, m: &MaterialInfo, cx: &mut App) -> SharedString {
        let mut parts = vec![card::kind_label(&m.kind, cx).to_string()];
        let info = self.asset_info(&m.id);
        match m.kind.as_str() {
            "image" => {
                if let Some((w, h)) = info.and_then(|a| a.width.zip(a.height)) {
                    parts.push(format!("{w} × {h}"));
                } else if let Some(asset) = m.asset.as_deref()
                    && let Some(pic) = previews::thumbnail(asset, MediaKind::Image, cx)
                {
                    parts.push(format!("{} × {}", pic.width, pic.height));
                }
            }
            "pdf" => {
                if let Some(asset) = m.asset.as_deref()
                    && let Some(pages) = previews::pdf_pages(asset, cx)
                {
                    parts.push(
                        tp(
                            cx,
                            keys::v5_files::PAGE_COUNT,
                            pages as u64,
                            &[("count", &pages)],
                        )
                        .to_string(),
                    );
                }
            }
            _ => {}
        }
        if let Some(size) = info.map(|a| a.size).filter(|s| *s > 0) {
            parts.push(previews::format_bytes(size));
        }
        parts.join(" · ").into()
    }

    fn aspect_h_over_w(&self, m: &MaterialInfo, cx: &mut App) -> f32 {
        if m.kind == "image"
            && let Some((w, h)) = self.asset_info(&m.id).and_then(|a| a.width.zip(a.height))
            && w > 0
            && h > 0
        {
            return h as f32 / w as f32;
        }
        if let Some((kind, asset)) = MediaKind::parse(&m.kind).zip(m.asset.as_deref())
            && let Some(pic) = previews::thumbnail(asset, kind, cx)
            && pic.width > 0
            && pic.height > 0
        {
            return pic.height as f32 / pic.width as f32;
        }
        if m.kind == "pdf" { 1.38 } else { 0.75 }
    }

    fn flash_strength(&self, asset_id: &str, window: &mut Window, cx: &mut App) -> f32 {
        UsageFlash::strength_for(&[format!("library-asset:{asset_id}")], window, cx)
    }

    /// A file's thumbnail with one sand dot on its corner when an open comment
    /// is on the file (directly, in a media module or as a prose embed);
    /// never a count, and the dot deepens while its card is lit in the review
    /// panel (`kernel-v5.md` §7).
    fn with_comment_dot(
        &self,
        m: &MaterialInfo,
        thumb: AnyElement,
        size: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let ids = match (&m.asset, self.book.v3()) {
            (Some(a), Some(b)) => b.any_asset_comments(a),
            _ => Vec::new(),
        };
        if ids.is_empty() {
            return thumb;
        }
        let theme = Theme::of(window, cx);
        let hot = dr_shell::ReviewFocus::get(cx)
            .cards
            .iter()
            .any(|c| ids.contains(c));
        div()
            .relative()
            .child(thumb)
            .child(
                div()
                    .absolute()
                    .top(px(-2.0))
                    .right(px(-2.0))
                    .child(sand::comment_dot(size, hot, theme.palette)),
            )
            .into_any_element()
    }

    fn drop_folder_for(&self, entry: &Entry) -> Option<String> {
        match entry {
            Entry::Folder { id, .. } => Some(id.clone()),
            Entry::Material { id, .. } => self
                .live_materials()
                .iter()
                .find(|m| &m.id == id)
                .and_then(|m| m.folder.clone())
                .filter(|f| self.live_folders().iter().any(|x| &x.id == f)),
        }
    }

    fn wrap_hover_card(
        &self,
        id_prefix: &str,
        key: &str,
        target: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.renaming.is_some() {
            return target;
        }
        let card_id = ElementId::Name(format!("library-card-{id_prefix}-{key}").into());
        let entity = cx.entity();
        let card_key = key.to_owned();
        let open = self.card_open.as_deref() == Some(key);
        HoverCard::new(card_id, target, move |window, cx| {
            entity.update(cx, |p, cx| p.card(&card_key, window, cx))
        })
        .beside()
        // Otherwise the pointer's (`force_open(false)` would hold it shut).
        .when(open, |c| c.force_open(true))
        .into_any_element()
    }

    fn list_row(
        &self,
        entry: &Entry,
        active: Option<&str>,
        id_prefix: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let key = entry.key();
        let this = cx.entity();
        let selected = self.picker.is_selected(&key);
        let is_active = matches!(entry, Entry::Material { id, .. } if Some(id.as_str()) == active);
        let flash = match entry {
            Entry::Material { id, .. } => self.flash_strength(id, window, cx) > 0.0,
            Entry::Folder { .. } => false,
        };
        let rid = |part: &str| ElementId::Name(format!("library-{id_prefix}-{part}-{key}").into());

        let cell: AnyElement = if let Some(r) = self.renaming.as_ref().filter(|r| r.key == key) {
            div()
                .relative()
                .min_h(px(theme.scale.row_height))
                .px(px(10.0))
                .py(px(4.0))
                .flex()
                .items_center()
                .child(SandFrame::new(rid("rename-frame"), is_active || flash))
                .child(div().flex_1().child(r.field.clone()))
                .into_any_element()
        } else {
            let (k, click) = (key.clone(), this.clone());
            let on_click = move |e: &ClickEvent, window: &mut Window, cx: &mut App| {
                click.update(cx, |p, cx| p.click(&k, e, window, cx))
            };
            match entry {
                Entry::Folder {
                    name, open, count, ..
                } => {
                    let lead = div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0))
                        .child(sand::icon(
                            if *open {
                                Icon::ChevronDown
                            } else {
                                Icon::ChevronRight
                            },
                            11.0,
                            p.ink(4).solid(),
                        ))
                        .child(sand::icon(
                            if *open {
                                Icon::FolderOpen
                            } else {
                                Icon::Folder
                            },
                            14.0,
                            p.ink(3).solid(),
                        ));
                    SandCell::new(rid("cell"), name.clone())
                        .font(Role::Structure)
                        .lead(lead)
                        .child(
                            div()
                                .flex_none()
                                .font_role(Role::Index)
                                .tabular_nums()
                                .type_px(theme.scale.caption, theme.scale.line_caption)
                                .text_color(p.muted().solid())
                                .child(count.to_string()),
                        )
                        .on_click(on_click)
                        .into_any_element()
                }
                Entry::Material { id, .. } => {
                    let Some(m) = self.live_materials().iter().find(|m| &m.id == id) else {
                        return div().into_any_element();
                    };
                    let title: SharedString = if m.title.trim().is_empty() {
                        t(cx, keys::top_timeline::untitled::LIBRARY_ITEM)
                    } else {
                        m.title.clone().into()
                    };
                    let sub = self.subline_of(m, cx);
                    let lead = card::thumb(m, 40.0, window, cx);
                    let lead = self.with_comment_dot(m, lead, 7.0, window, cx);
                    SandCell::new(rid("cell"), title)
                        .lead(lead)
                        .subline(sub)
                        .selected(is_active || flash)
                        .on_click(on_click)
                        .into_any_element()
                }
            }
        };

        let target = self.picker.target(&key);
        let t_len = target.len();
        let label: SharedString = if t_len > 1 {
            tp(
                cx,
                keys::v5_files::ITEM_COUNT,
                t_len as u64,
                &[("count", &t_len)],
            )
        } else {
            self.name_of(&key).into()
        };
        let drag = make_drag(self.book_id(), target, label);
        let into = self.drop_folder_for(entry);
        let (into_a, into_b) = (into.clone(), into);
        let material_target = match entry {
            Entry::Material { id, .. } => Some(id.clone()),
            Entry::Folder { .. } => None,
        };
        let wash = p.wash_accent();
        let with_card = self.wrap_hover_card(id_prefix, &key, cell, cx);
        let debug_mat = material_target.clone();
        div()
            .id(rid("row"))
            .when_some(debug_mat, |d, mid| {
                d.debug_selector(move || format!("library-card-{mid}"))
            })
            .pl(px(entry.depth() as f32 * 18.0))
            .rounded(px(radius::SM))
            .when(selected && !is_active, |d| d.bg(p.wash_accent()))
            .on_drag(drag, |drag, _, _, cx| {
                cx.new(|_| DragGhost {
                    label: drag.label.clone(),
                })
            })
            .drag_over::<MaterialDrag>(move |st, _, _, _| st.bg(wash))
            .on_drop(cx.listener(move |p, drag: &MaterialDrag, _, cx| {
                if drag.book != p.book_id() {
                    return;
                }
                if let Some(before_id) = &material_target
                    && drag.folders.is_empty()
                    && drag.assets.len() == 1
                {
                    p.reorder_material_before(&drag.assets[0], before_id, cx);
                } else {
                    p.move_to(drag_selection(drag), into_a.clone(), cx);
                }
            }))
            .drag_over::<ExternalPaths>(move |st, _, _, _| st.bg(wash))
            .on_drop(cx.listener(move |p, paths: &ExternalPaths, _, cx| {
                p.import_paths(paths.paths().to_vec(), into_b.clone(), cx)
            }))
            .child(with_card)
            .into_any_element()
    }

    fn current_list_row(
        &self,
        item: &CurrentItem,
        active: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(m) = self.live_materials().iter().find(|m| m.id == item.asset_id) else {
            return div().into_any_element();
        };
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let key = folders::material_key(&m.id);
        let is_active = active == Some(m.id.as_str());
        let flash = self.flash_strength(&m.id, window, cx) > 0.0;
        let selected = self.picker.is_selected(&key);
        let rid = |part: &str| ElementId::Name(format!("library-cur-{part}-{key}").into());
        let title: SharedString = if m.title.trim().is_empty() {
            t(cx, keys::top_timeline::untitled::LIBRARY_ITEM)
        } else {
            m.title.clone().into()
        };
        let click = cx.entity();
        let k = key.clone();
        let cell = if let Some(r) = self.renaming.as_ref().filter(|r| r.key == key) {
            div()
                .relative()
                .min_h(px(34.0))
                .px(px(8.0))
                .py(px(3.0))
                .flex()
                .items_center()
                .child(SandFrame::new(rid("rename-frame"), is_active || flash))
                .child(div().flex_1().child(r.field.clone()))
                .into_any_element()
        } else {
            SandCell::new(rid("cell"), title)
                .lead({
                    let thumb = card::thumb(m, 28.0, window, cx);
                    self.with_comment_dot(m, thumb, 7.0, window, cx)
                })
                .selected(is_active || flash)
                .child(
                    div()
                        .flex_none()
                        .font_role(Role::Ui)
                        .type_px(theme.scale.caption, theme.scale.line_caption)
                        .text_color(p.ink(4).solid())
                        .child(item.module_name.clone()),
                )
                .on_click(move |e: &ClickEvent, window: &mut Window, cx: &mut App| {
                    click.update(cx, |p, cx| p.click(&k, e, window, cx))
                })
                .into_any_element()
        };
        let drag = make_drag(
            self.book_id(),
            self.picker.target(&key),
            self.name_of(&key).into(),
        );
        let with_card = self.wrap_hover_card("cur", &key, cell, cx);
        div()
            .id(rid("row"))
            .rounded(px(radius::SM))
            .when(selected && !is_active, |d| d.bg(p.wash_accent()))
            .on_drag(drag, |drag, _, _, cx| {
                cx.new(|_| DragGhost {
                    label: drag.label.clone(),
                })
            })
            .child(with_card)
            .into_any_element()
    }

    fn masonry_grid<'a>(
        &self,
        items: Vec<MasonryEntry<'a>>,
        active: Option<&str>,
        id_prefix: &str,
        width_plan: MasonryWidthPlan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if items.is_empty() {
            return div().w_full().h(px(0.0)).into_any_element();
        }
        let theme = Theme::of(window, cx);
        let rail = theme.density.rail();
        let col_gap = rail.item_gap;
        let pad_x = rail.pad_x + surface::HAIRLINE;
        let title_h = theme.scale.line_body;
        let sub_h = theme.scale.line_caption;

        let specs: Vec<MasonryCardSpec> = items
            .iter()
            .map(|item| match item {
                MasonryEntry::Folder(..) => MasonryCardSpec {
                    is_folder: true,
                    h_over_w: 1.0,
                },
                MasonryEntry::File(m, _) => MasonryCardSpec {
                    is_folder: false,
                    h_over_w: self.aspect_h_over_w(m, cx),
                },
            })
            .collect();

        let (layout, animating) = match width_plan {
            MasonryWidthPlan::Settled { main_w, full_w } => (
                compute_masonry_layout(main_w, full_w, pad_x, col_gap, title_h, sub_h, &specs),
                false,
            ),
            MasonryWidthPlan::Animating {
                narrow_w,
                wide_w,
                full_w,
                progress,
            } => {
                let narrow = compute_masonry_layout(
                    narrow_w, narrow_w, pad_x, col_gap, title_h, sub_h, &specs,
                );
                let wide =
                    compute_masonry_layout(wide_w, full_w, pad_x, col_gap, title_h, sub_h, &specs);
                (interpolate_masonry_layout(&narrow, &wide, progress), true)
            }
        };

        let places = items.iter().zip(&layout.rects).map(|(item, rect)| {
            let key = match item {
                MasonryEntry::Folder(f, ..) => folders::folder_key(&f.id),
                MasonryEntry::File(m, _) => folders::material_key(&m.id),
            };
            (key, (rect.y, rect.y + rect.h))
        });
        self.grids.lay(id_prefix, layout.total_h, places.collect());
        let (drawn, scroll) = (self.grids.drawn(), self.scroll.clone());
        let (grid, height) = (id_prefix.to_owned(), layout.total_h);
        let place_probe = canvas(
            move |bounds, _, _| {
                let top = bounds.top() - scroll.bounds().top() - scroll.offset().y;
                drawn.borrow_mut().insert(grid, (f32::from(top), height));
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .size_0();

        let cards = items.into_iter().zip(layout.rects).map(|(item, rect)| {
            let card_el = match item {
                MasonryEntry::Folder(f, previews_in, count) => self.masonry_folder_card(
                    f,
                    &previews_in,
                    count,
                    rect,
                    title_h,
                    animating,
                    id_prefix,
                    window,
                    cx,
                ),
                MasonryEntry::File(m, module_tag) => self.masonry_file_card(
                    m, module_tag, rect, title_h, sub_h, animating, active, id_prefix, window, cx,
                ),
            };
            div()
                .absolute()
                .left(px(rect.x))
                .top(px(rect.y))
                .w(px(rect.w))
                .child(card_el)
        });

        div()
            .relative()
            .w_full()
            // Its cards are placed, so it has no content of its own to keep
            // the scrolling column from pressing it down to the window.
            .flex_none()
            .h(px(height))
            .child(place_probe)
            .children(cards)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn masonry_file_card(
        &self,
        m: &MaterialInfo,
        module_tag: Option<SharedString>,
        rect: MasonryCardRect,
        title_h: f32,
        sub_h: f32,
        animating: bool,
        active: Option<&str>,
        id_prefix: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let key = folders::material_key(&m.id);
        let is_active = active == Some(m.id.as_str());
        let flash = self.flash_strength(&m.id, window, cx) > 0.0;
        let selected = self.picker.is_selected(&key);
        let rid =
            |part: &str| ElementId::Name(format!("library-mc-{id_prefix}-{part}-{key}").into());

        let picture = MediaKind::parse(&m.kind)
            .zip(m.asset.as_deref())
            .and_then(|(kind, asset)| previews::thumbnail(asset, kind, cx));
        let pic_sel = format!("library-mc-pic-{}", m.id);
        let pic_box = div()
            .debug_selector(move || pic_sel.clone())
            .w_full()
            .h(px(rect.media_h))
            .overflow_hidden()
            .rounded(px(radius::SM))
            .border(px(surface::HAIRLINE))
            .border_color(p.hairline())
            .bg(p.page.alpha(0.75))
            .flex()
            .items_center()
            .justify_center();
        let pic_box = match picture {
            Some(pic) => pic_box.child(img(pic.image).size_full().object_fit(ObjectFit::Contain)),
            None => pic_box.child(sand::icon(
                if m.kind == "pdf" {
                    Icon::FileText
                } else {
                    Icon::Image
                },
                20.0,
                p.ink(4).solid(),
            )),
        };
        let pic_box = self.with_comment_dot(m, pic_box.into_any_element(), 8.0, window, cx);

        let title_el: AnyElement = if let Some(r) = self.renaming.as_ref().filter(|r| r.key == key)
        {
            div()
                .w_full()
                .min_h(px(title_h))
                .child(r.field.clone())
                .into_any_element()
        } else {
            let title: SharedString = if m.title.trim().is_empty() {
                t(cx, keys::top_timeline::untitled::LIBRARY_ITEM)
            } else {
                m.title.clone().into()
            };
            div()
                .w_full()
                .h(px(title_h))
                .overflow_hidden()
                .whitespace_nowrap()
                .font_role(Role::Ui)
                .type_px(s.secondary, s.line_body)
                .weight(weight::MEDIUM)
                .text_color(p.ink(1).solid())
                .child(title)
                .into_any_element()
        };
        let sub = if self.filled(cx) || self.file_gone(m, cx) {
            self.subline_of(m, cx)
        } else {
            module_tag.unwrap_or_else(|| self.subline_of(m, cx))
        };
        let click = cx.entity();
        let k = key.clone();

        let card_sel = format!("library-card-{}", m.id);
        let card_box = glass::glass_box(
            rid("box"),
            GlassKind::Hidden,
            Mode::default(),
            selected && !is_active,
            Spec::new(Tone::Clear, radius::SM),
            window,
            cx,
        )
        .debug_selector(move || card_sel.clone())
        .relative()
        .w_full()
        .p(px(MASONRY_CARD_PAD))
        // The picture begins a gap down, where it stood while the frame at
        // rest took a place above it (it takes none now, r1206).
        .pt(px(MASONRY_FILE_PAD_TOP))
        .flex()
        .flex_col()
        .gap(px(MASONRY_CARD_GAP))
        .rounded(px(radius::SM))
        .cursor_pointer()
        .child(SandFrame::new(rid("frame"), is_active || flash))
        .child(pic_box)
        .child(title_el)
        .child(
            div()
                .w_full()
                .h(px(sub_h))
                .overflow_hidden()
                .whitespace_nowrap()
                .font_role(Role::Index)
                .type_px(s.caption, s.line_caption)
                .text_color(p.muted().solid())
                .child(sub),
        )
        .on_click(move |e: &ClickEvent, window: &mut Window, cx: &mut App| {
            click.update(cx, |p, cx| p.click(&k, e, window, cx))
        })
        .into_any_element();

        if animating {
            return card_box;
        }

        let drag = make_drag(
            self.book_id(),
            self.picker.target(&key),
            self.name_of(&key).into(),
        );
        let before_id = m.id.clone();
        let into = m
            .folder
            .clone()
            .filter(|fid| self.live_folders().iter().any(|f| &f.id == fid));
        let wash = p.wash_accent();
        let with_card = self.wrap_hover_card(id_prefix, &key, card_box, cx);
        div()
            .id(rid("wrap"))
            .w_full()
            .on_drag(drag, |drag, _, _, cx| {
                cx.new(|_| DragGhost {
                    label: drag.label.clone(),
                })
            })
            .drag_over::<MaterialDrag>(move |st, _, _, _| st.bg(wash))
            .on_drop(cx.listener(move |p, drag: &MaterialDrag, _, cx| {
                if drag.book != p.book_id() {
                    return;
                }
                if drag.folders.is_empty() && drag.assets.len() == 1 {
                    p.reorder_material_before(&drag.assets[0], &before_id, cx);
                } else {
                    p.move_to(drag_selection(drag), into.clone(), cx);
                }
            }))
            .child(with_card)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn masonry_folder_card(
        &self,
        folder: &GroupInfo,
        previews_in: &[&MaterialInfo],
        count: usize,
        rect: MasonryCardRect,
        title_h: f32,
        animating: bool,
        id_prefix: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let key = folders::folder_key(&folder.id);
        let selected = self.picker.is_selected(&key);
        let rid =
            |part: &str| ElementId::Name(format!("library-mf-{id_prefix}-{part}-{key}").into());

        let mosaic_cell = |idx: usize, _window: &mut Window, cx: &mut App| -> AnyElement {
            let slot = div()
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_hidden()
                .bg(p.page.alpha(0.65))
                .border(px(surface::HAIRLINE))
                .border_color(p.hairline());
            if let Some(m) = previews_in.get(idx) {
                if let Some((kind, asset)) = MediaKind::parse(&m.kind).zip(m.asset.as_deref())
                    && let Some(pic) = previews::thumbnail(asset, kind, cx)
                {
                    return slot
                        .child(img(pic.image).size_full().object_fit(ObjectFit::Cover))
                        .into_any_element();
                }
                return slot
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(sand::icon(
                        if m.kind == "pdf" {
                            Icon::FileText
                        } else {
                            Icon::Image
                        },
                        14.0,
                        p.ink(4).solid(),
                    ))
                    .into_any_element();
            }
            slot.into_any_element()
        };

        let c0 = mosaic_cell(0, window, cx);
        let c1 = mosaic_cell(1, window, cx);
        let c2 = mosaic_cell(2, window, cx);
        let c3 = mosaic_cell(3, window, cx);
        let mosaic = div()
            .w_full()
            .h(px(rect.media_h))
            .overflow_hidden()
            .rounded(px(radius::SM))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_row()
                    .gap(px(2.0))
                    .child(c0)
                    .child(c1),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_row()
                    .gap(px(2.0))
                    .child(c2)
                    .child(c3),
            );

        let name_row: AnyElement = if let Some(r) = self.renaming.as_ref().filter(|r| r.key == key)
        {
            div()
                .w_full()
                .min_h(px(title_h))
                .child(r.field.clone())
                .into_any_element()
        } else {
            div()
                .w_full()
                .h(px(title_h))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(sand::icon(Icon::Folder, 13.0, p.ink(3).solid()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .font_role(Role::Structure)
                        .type_px(s.secondary, s.line_body)
                        .text_color(p.ink(1).solid())
                        .child(folder.name.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .font_role(Role::Index)
                        .tabular_nums()
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.muted().solid())
                        .child(count.to_string()),
                )
                .into_any_element()
        };

        let click = cx.entity();
        let fid = folder.id.clone();
        let folder_sel = format!("library-folder-card-{}", folder.id);
        let card_box = glass::glass_box(
            rid("box"),
            GlassKind::Hidden,
            Mode::default(),
            selected,
            Spec::new(Tone::Clear, radius::SM),
            window,
            cx,
        )
        .debug_selector(move || folder_sel.clone())
        .w_full()
        .p(px(MASONRY_CARD_PAD))
        .flex()
        .flex_col()
        .gap(px(MASONRY_CARD_GAP))
        .rounded(px(radius::SM))
        .cursor_pointer()
        .child(mosaic)
        .child(name_row)
        .on_click(move |_, _, cx| {
            let fid = fid.clone();
            click.update(cx, |p, cx| p.set_masonry_folder(Some(fid), cx));
        })
        .into_any_element();

        if animating {
            return card_box;
        }

        let drag = make_drag(
            self.book_id(),
            self.picker.target(&key),
            folder.name.clone().into(),
        );
        let into_a = Some(folder.id.clone());
        let into_b = Some(folder.id.clone());
        let wash = p.wash_accent();
        let with_card = self.wrap_hover_card(id_prefix, &key, card_box, cx);
        div()
            .id(rid("wrap"))
            .w_full()
            .on_drag(drag, |drag, _, _, cx| {
                cx.new(|_| DragGhost {
                    label: drag.label.clone(),
                })
            })
            .drag_over::<MaterialDrag>(move |st, _, _, _| st.bg(wash))
            .on_drop(cx.listener(move |p, drag: &MaterialDrag, _, cx| {
                if drag.book != p.book_id() {
                    return;
                }
                p.move_to(drag_selection(drag), into_a.clone(), cx)
            }))
            .drag_over::<ExternalPaths>(move |st, _, _, _| st.bg(wash))
            .on_drop(cx.listener(move |p, paths: &ExternalPaths, _, cx| {
                p.import_paths(paths.paths().to_vec(), into_b.clone(), cx)
            }))
            .child(with_card)
            .into_any_element()
    }

    fn trashed_folder_row(
        &self,
        folder: &AssetFolderInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let key = format!("tf:{}", folder.id);
        let rid = |part: &str| ElementId::Name(format!("library-trash-{part}-{key}").into());
        let cell = SandCell::new(rid("cell"), folder.name.clone())
            .font(Role::Structure)
            .lead(sand::icon(Icon::Folder, 14.0, p.ink(4).solid()))
            .into_any_element();
        let with_card = self.wrap_hover_card("trash", &key, cell, cx);
        div()
            .id(rid("row"))
            .opacity(0.55)
            .child(with_card)
            .into_any_element()
    }

    fn trashed_asset_row(
        &self,
        asset: &AssetInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = format!("ti:{}", asset.id);
        let rid = |part: &str| ElementId::Name(format!("library-trash-{part}-{key}").into());
        let info = MaterialInfo {
            id: asset.id.clone(),
            title: asset.name.clone(),
            kind: asset.kind.clone(),
            asset: Some(asset.id.clone()),
            folder: asset.folder.clone(),
            pos: asset.pos.clone(),
            task_todos: false,
            description: String::new(),
            entry: None,
            module: None,
        };
        let title: SharedString = if info.title.trim().is_empty() {
            t(cx, keys::top_timeline::untitled::LIBRARY_ITEM)
        } else {
            info.title.clone().into()
        };
        let sub = card::kind_label(&info.kind, cx);
        let cell = SandCell::new(rid("cell"), title)
            .lead(card::thumb(&info, 40.0, window, cx))
            .subline(sub)
            .into_any_element();
        let with_card = self.wrap_hover_card("trash", &key, cell, cx);
        div()
            .id(rid("row"))
            .opacity(0.55)
            .child(with_card)
            .into_any_element()
    }

    fn section_header(
        id: &'static str,
        title: SharedString,
        count: Option<usize>,
        collapsed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        on_toggle: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let mut header = SectionHeader::new(title).structure().trailing(sand::icon(
            if collapsed {
                Icon::ChevronRight
            } else {
                Icon::ChevronDown
            },
            11.0,
            p.ink(4).solid(),
        ));
        if let Some(n) = count {
            header = header.count(n.to_string());
        }
        div()
            .id(id)
            .min_h(px(if theme.touch() { 44.0 } else { 24.0 }))
            .px(px(6.0))
            .rounded(px(radius::SM))
            .cursor_pointer()
            .hover(move |st| st.bg(p.wash_hover()))
            .flex()
            .items_center()
            .child(header)
            .on_click(cx.listener(move |p, _: &ClickEvent, _, cx| on_toggle(p, cx)))
            .into_any_element()
    }

    /// The section of a file's card that says where it is used; a press goes
    /// there. `None`: nowhere.
    fn used_in(
        &self,
        asset: &str,
        id: &dyn Fn(&str) -> ElementId,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Vec<AnyElement>> {
        let (p, s) = (theme.palette, theme.scale);
        let usages = self.usages_of(asset).to_vec();
        if usages.is_empty() {
            return None;
        }
        let mut usage_rows: Vec<AnyElement> = vec![
            div()
                .px(px(m::HOVER_CARD_PAD))
                .pb(px(2.0))
                .font_role(Role::Index)
                .type_px(s.caption, s.line_caption)
                .text_color(p.muted().solid())
                .child(t(cx, keys::v5_files::USED_IN))
                .into_any_element(),
        ];
        for (i, u) in usages.into_iter().enumerate() {
            let entity = cx.entity();
            let (mark_kind, mark_color) = u
                .entry_id
                .parse()
                .ok()
                .map(|eid| {
                    self.book.mark(&NavTarget::Entry {
                        id: eid,
                        module: None,
                    })
                })
                .unwrap_or_else(|| {
                    let k = if u.is_chapter {
                        sand::Kind::Chapter(dr_shell::book::seal_of(&u.entry_id))
                    } else {
                        sand::Kind::Element
                    };
                    (
                        k,
                        u.entry_color.as_deref().and_then(dr_shell::book::color_of),
                    )
                });
            let mark = match mark_color {
                Some(c) => KindMark::new(id(&format!("use-mark-{i}")), mark_kind).color(c),
                None => KindMark::new(id(&format!("use-mark-{i}")), mark_kind),
            };
            let entry_title = u.entry_title.clone();
            let mod_name = u.module_name.clone();
            usage_rows.push(
                div()
                    .id(id(&format!("use-{i}")))
                    .mx(px(m::HOVER_CARD_PAD - 8.0))
                    .px(px(8.0))
                    .py(px(4.0))
                    .rounded(px(radius::MENU_ROW))
                    .cursor_pointer()
                    .role(gpui::Role::MenuItem)
                    .aria_label(format!("{entry_title} {mod_name}"))
                    .hover(move |st| st.bg(p.wash_hover()))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(7.0))
                    .child(mark)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .font_role(Role::Ui)
                            .type_px(s.secondary, s.line_body)
                            .text_color(p.ink(1).solid())
                            .child(entry_title),
                    )
                    .when(!mod_name.is_empty(), |d| {
                        d.child(
                            div()
                                .flex_none()
                                .font_role(Role::Index)
                                .type_px(s.caption, s.line_caption)
                                .text_color(p.muted().solid())
                                .child(mod_name),
                        )
                    })
                    .on_click(move |_, _, cx| {
                        let u = u.clone();
                        entity.update(cx, |p, cx| {
                            p.card_open = None;
                            p.jump_to_usage(&u, cx);
                        });
                    })
                    .into_any_element(),
            );
        }
        Some(usage_rows)
    }

    /// Hover card for a live file, live folder, multi-selection, or trashed item.
    pub(crate) fn card(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let s = theme.scale;
        let this = cx.entity();
        let id = |part: &str| ElementId::Name(format!("library-hc-{part}-{key}").into());
        let title: SharedString = {
            let name = self.name_of(key);
            if name.trim().is_empty() {
                t(cx, keys::top_timeline::untitled::LIBRARY_ITEM)
            } else {
                name.into()
            }
        };
        let action = |part: &str, icon: Icon, label: SharedString, run: RowAction| {
            let entity = this.clone();
            CardAction::new(id(part), icon, label)
                .on_click(move |_, window, cx| {
                    let run = run.clone();
                    entity.update(cx, |p, cx| {
                        p.card_open = None;
                        run(p, window, cx);
                    })
                })
                .into_any_element()
        };

        // Trashed folder in Recently Deleted (`恢复`, `永久删除`).
        if let Some(fid) = key.strip_prefix("tf:") {
            let fid_restore = fid.to_owned();
            let fid_purge = fid.to_owned();
            let restore = action(
                "restore",
                Icon::Rotate,
                t(cx, keys::v5_files::RESTORE),
                Rc::new(move |p, _, cx| p.restore_trashed_folder(fid_restore.clone(), cx)),
            );
            let purge = CardAction::new(id("purge"), Icon::Trash, t(cx, keys::v5_files::PURGE))
                .danger()
                .on_click({
                    let entity = this.clone();
                    move |_, window, cx| {
                        let fid = fid_purge.clone();
                        entity.update(cx, |p, cx| {
                            p.card_open = None;
                            p.ask_purge_folder(fid, window, cx);
                        })
                    }
                })
                .into_any_element();
            return CardBody::new(id("body"), title)
                .section(vec![restore])
                .section(vec![purge])
                .into_any_element();
        }

        // Trashed file in Recently Deleted (`恢复`, `永久删除`).
        if let Some(aid) = key.strip_prefix("ti:") {
            let kind = self
                .trashed_assets()
                .iter()
                .find(|a| a.id == aid)
                .map(|a| card::kind_label(&a.kind, cx))
                .unwrap_or_default();
            let aid_restore = aid.to_owned();
            let aid_purge = aid.to_owned();
            let restore = action(
                "restore",
                Icon::Rotate,
                t(cx, keys::v5_files::RESTORE),
                Rc::new(move |p, _, cx| p.restore_trashed_asset(aid_restore.clone(), cx)),
            );
            let purge = CardAction::new(id("purge"), Icon::Trash, t(cx, keys::v5_files::PURGE))
                .danger()
                .on_click({
                    let entity = this.clone();
                    move |_, window, cx| {
                        let aid = aid_purge.clone();
                        entity.update(cx, |p, cx| {
                            p.card_open = None;
                            p.ask_purge_asset(aid, window, cx);
                        })
                    }
                })
                .into_any_element();
            let used = self.used_in(aid, &id, &theme, cx);
            let mut body = CardBody::new(id("body"), title).meta(kind);
            if let Some(rows) = used {
                body = body.section(rows);
            }
            return body
                .section(vec![restore])
                .section(vec![purge])
                .into_any_element();
        }

        let sel = self.picker.target(key);
        let live_folders = self.live_folders().to_vec();
        let live_materials = self.live_materials().to_vec();
        let tree = Tree::new_ordered(&live_folders, &live_materials, None);

        let current_parent = if sel.len() > 1 {
            None
        } else if let Some(f) = sel.folders.first() {
            live_folders
                .iter()
                .find(|x| &x.id == f)
                .and_then(|x| x.parent.clone())
        } else {
            sel.materials.first().and_then(|m| {
                live_materials
                    .iter()
                    .find(|x| &x.id == m)
                    .and_then(|x| x.folder.clone())
            })
        };

        let move_expanded = self.move_open_for.as_deref() == Some(key);
        let toggle_entity = this.clone();
        let toggle_key = key.to_owned();
        let touch = theme.touch();
        let mut moves: Vec<AnyElement> = vec![
            div()
                .id(id("move-toggle"))
                .debug_selector(|| "library-hc-move-toggle".into())
                .mx(px(m::HOVER_CARD_PAD - 8.0))
                .px(px(8.0))
                .py(px(if touch { 0.0 } else { 4.0 }))
                .when(touch, |el| el.h(px(s.menu_row)))
                .rounded(px(radius::MENU_ROW))
                .cursor_pointer()
                .role(gpui::Role::MenuItem)
                .aria_label(t(cx, keys::v5_files::MOVE_TO_FOLDER))
                .hover(move |st| st.bg(p.wash_hover()))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .font_role(Role::Index)
                .type_px(s.secondary, s.line_body)
                .text_color(p.ink(2).solid())
                .child(sand::icon(Icon::Folder, 14.0, p.ink(3).solid()))
                .child(div().flex_1().child(t(cx, keys::v5_files::MOVE_TO_FOLDER)))
                .child(sand::icon(
                    if move_expanded {
                        Icon::ChevronDown
                    } else {
                        Icon::ChevronRight
                    },
                    11.0,
                    p.ink(4).solid(),
                ))
                .on_click(move |_, _, cx| {
                    let k = toggle_key.clone();
                    toggle_entity.update(cx, |p, cx| {
                        if p.move_open_for.as_deref() == Some(k.as_str()) {
                            p.move_open_for = None;
                        } else {
                            p.move_open_for = Some(k);
                        }
                        cx.notify();
                    });
                })
                .into_any_element(),
        ];
        if touch {
            // A card held open closes with a row that acts; this one unfolds.
            moves = vec![
                div()
                    .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .children(moves)
                    .into_any_element(),
            ];
        }
        if move_expanded {
            let root_label = t(cx, keys::v5_files::TOP_LEVEL).to_string();
            let single = sel.len() <= 1;
            for (i, choice) in tree
                .choices(&sel, current_parent.as_deref(), &root_label)
                .into_iter()
                .enumerate()
            {
                let (entity, s_move, to) = (this.clone(), sel.clone(), choice.folder.clone());
                let icon = if choice.folder.is_some() {
                    Icon::Folder
                } else {
                    Icon::FolderNone
                };
                let here = single && choice.current;
                let row = CardAction::new(id(&format!("move-{i}")), icon, choice.path.clone())
                    .current(here);
                moves.push(if here {
                    row.into_any_element()
                } else {
                    row.on_click(move |_, _, cx| {
                        entity.update(cx, |p, cx| {
                            p.card_open = None;
                            p.move_to(s_move.clone(), to.clone(), cx);
                        })
                    })
                    .into_any_element()
                });
            }
        }

        let delete = {
            let s_del = sel.clone();
            let entity = this.clone();
            CardAction::new(
                id("delete"),
                Icon::Trash,
                t(cx, keys::v5_files::MOVE_TO_TRASH),
            )
            .danger()
            .on_click(move |_, _, cx| {
                entity.update(cx, |p, cx| {
                    p.card_open = None;
                    p.delete(s_del.clone(), cx);
                })
            })
            .into_any_element()
        };

        if sel.len() > 1 {
            let n = sel.len();
            return CardBody::new(id("body"), title)
                .count(tp(
                    cx,
                    keys::v5_files::ITEM_COUNT,
                    n as u64,
                    &[("count", &n)],
                ))
                .section(moves)
                .section(vec![delete])
                .into_any_element();
        }

        let rename = {
            let k = key.to_owned();
            action(
                "rename",
                Icon::Edit,
                t(cx, keys::v5_files::RENAME),
                Rc::new(move |p, window, cx| p.start_rename(&k, window, cx)),
            )
        };

        // Live folder hover card (`v5-tracks.md` line 395).
        if let Some(folder_id) = key.strip_prefix("f:") {
            let total = tree.total(folder_id);
            let f_open = folder_id.to_owned();
            let f_sub = folder_id.to_owned();
            let open_action = action(
                "open",
                Icon::ArrowOut,
                t(cx, keys::v5_files::OPEN),
                Rc::new(move |p, _, cx| {
                    if p.view_mode == ViewMode::Masonry {
                        p.set_masonry_folder(Some(f_open.clone()), cx);
                    } else {
                        p.set_open(&f_open, true, cx);
                    }
                }),
            );
            let new_sub = action(
                "new-sub",
                Icon::FolderPlus,
                t(cx, keys::v5_files::NEW_SUBFOLDER),
                Rc::new(move |p, _, cx| p.new_folder(Some(f_sub.clone()), cx)),
            );
            let f_exp = folder_id.to_owned();
            let expand_all = action(
                "expand-all",
                Icon::ChevronDown,
                t(cx, keys::v5_files::EXPAND_ALL),
                Rc::new(move |p, _, cx| p.set_open_all(&f_exp, true, cx)),
            );
            let f_col = folder_id.to_owned();
            let collapse_all = action(
                "collapse-all",
                Icon::ChevronRight,
                t(cx, keys::v5_files::COLLAPSE_ALL),
                Rc::new(move |p, _, cx| p.set_open_all(&f_col, false, cx)),
            );
            return CardBody::new(id("body"), title)
                .meta(tp(
                    cx,
                    keys::v5_files::FILE_COUNT,
                    total as u64,
                    &[("count", &total)],
                ))
                .section(vec![open_action, rename, new_sub, expand_all, collapse_all])
                .section(moves)
                .section(vec![delete])
                .into_any_element();
        }

        // Live file hover card (`v5-tracks.md` line 396).
        let material_id = key.trim_start_matches("i:").to_owned();
        let meta_line = live_materials
            .iter()
            .find(|m| m.id == material_id)
            .map(|m| self.file_meta_line(m, cx))
            .unwrap_or_default();

        let mut body = CardBody::new(id("body"), title).meta(meta_line);
        if let Some(line) = self.lib.as_ref().and_then(|lib| {
            let size = self.asset_info(&material_id)?.size;
            card::does_not_sync(lib, &material_id, size, cx)
        }) {
            body = body.summary(line);
        }

        if let Some(rows) = self.used_in(&material_id, &id, &theme, cx) {
            body = body.section(rows);
        }

        let m_open = material_id.clone();
        let m_sys = material_id.clone();
        // T6: a comment on the whole file, or on a region of it drawn in the
        // viewer (`kernel-v5.md` §7, `v5-tracks.md` §T6).
        let comment_asset = live_materials
            .iter()
            .find(|m| m.id == material_id)
            .and_then(|m| m.asset.clone());
        let comment_actions: Vec<AnyElement> = match comment_asset {
            Some(asset) if self.book.v3().is_some() => {
                let asset_a = asset.clone();
                let asset_b = asset;
                vec![
                    action(
                        "write-comment",
                        Icon::CommentPlus,
                        t(cx, keys::v3_review::WRITE_COMMENT),
                        Rc::new(move |p, window, cx| {
                            p.card_open = None;
                            if let Some(ws) = p.shell.upgrade() {
                                let asset = asset_a.clone();
                                ws.update(cx, |ws, cx| {
                                    ws.open_asset_composer(&asset, None, None, window, cx)
                                });
                            }
                        }),
                    ),
                    action(
                        "frame-comment",
                        Icon::Fullscreen,
                        t(cx, keys::v3_review::DRAW_REGION_COMMENT),
                        Rc::new(move |p, _, cx| {
                            p.card_open = None;
                            if let Some(ws) = p.shell.upgrade() {
                                let scope = dr_shell::FrameScope::Asset {
                                    asset: asset_b.clone(),
                                };
                                ws.update(cx, |ws, cx| ws.open_frame_viewer(scope, cx));
                            }
                        }),
                    ),
                ]
            }
            _ => Vec::new(),
        };
        let actions = vec![
            action(
                "open",
                Icon::ArrowOut,
                t(cx, keys::v5_files::OPEN),
                Rc::new(move |p, _, cx| p.open(&m_open, Open::KEEP, cx)),
            ),
            action(
                "open-system",
                Icon::GateOut,
                t(cx, keys::v5_files::OPEN_IN_SYSTEM),
                Rc::new(move |p, _, cx| p.open_in_system(&m_sys, cx)),
            ),
            rename,
        ];

        body = body.section(actions);
        if !comment_actions.is_empty() {
            body = body.section(comment_actions);
        }
        body.section(moves).section(vec![delete]).into_any_element()
    }

    fn render_sheet(
        &self,
        asset_id: &str,
        page: Entity<MediaPage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let title: SharedString = self
            .live_materials()
            .iter()
            .find(|m| m.id == asset_id)
            .or_else(|| self.book.material_info(asset_id))
            .map(|m| m.title.as_str())
            .filter(|name| !name.trim().is_empty())
            .map(|name| name.to_owned().into())
            .unwrap_or_else(|| t(cx, keys::top_timeline::untitled::LIBRARY_ITEM));
        let leading = div()
            .min_w_0()
            .flex_1()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .child(
                KindMark::new("se-sheet-head-mark", sand::Kind::Material)
                    .color(p.ink(2))
                    .scale(13.0 / 14.0),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_shrink_1()
                    .truncate()
                    .font_role(Role::Structure)
                    .type_px(s.secondary, s.line_caption)
                    .weight(weight::BOLD)
                    .text_color(p.ink(1).solid())
                    .child(title),
            )
            .into_any_element();
        let head_actions = vec![
            Button::new(
                "se-sheet-open-tab",
                t(cx, keys::super_element::isles::island::OPEN_IN_TAB),
            )
            .text()
            .small()
            .on_click(cx.listener(|this, _, _, cx| this.open_sheet_in_tab(cx)))
            .into_any_element(),
            Button::new(
                "se-sheet-close",
                t(cx, keys::super_element::isles::detail::CLOSE),
            )
            .text()
            .small()
            .icon(Icon::Close)
            .on_click(cx.listener(|this, _, _, cx| {
                this.close_sheet(cx);
            }))
            .into_any_element(),
        ];
        let header = side_sheet_header(leading, head_actions, window, cx);
        let body = div()
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(page)
            .into_any_element();
        side_sheet_frame(
            "library-sheet",
            t(cx, keys::super_element::isles::island::RESIZE),
            header,
            body,
            window,
            cx,
        )
    }
}

impl Render for LibraryPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.snapshot_wanted {
            self.reload_snapshot(cx);
        }
        let filled = self.filled(cx);
        if !filled && self.sheet_asset.is_some() {
            self.sheet_asset = None;
            self.sheet_page = None;
        }
        let width_plan = self.masonry_width_plan(cx);
        self.grids.begin();
        let pane_animating = self.pane_geometry.is_some_and(|g| !geom_is_settled(g));
        dr_ui::anim::keep_going(pane_animating, window);
        if let Some(reveal_id) = self.pending_reveal.clone()
            && self.live_materials().iter().any(|m| m.id == reveal_id)
        {
            self.reveal_and_flash_asset(&reveal_id, cx);
        }
        if let Some((key, select_all)) = self.rename_when_shown.clone()
            && self.order().contains(&key)
        {
            self.rename_when_shown = None;
            self.start_rename_mode(&key, select_all, window, cx);
        }

        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let rail = theme.density.rail();
        let active = self.sheet_asset.clone().or_else(|| self.active(cx));

        let live_folders = self.live_folders().to_vec();
        let live_materials = self.live_materials().to_vec();
        let trashed_folders = self.trashed_folders().to_vec();
        let trashed_assets = self.trashed_assets().to_vec();

        let mut children: Vec<AnyElement> = Vec::new();

        if self.view_mode == ViewMode::Masonry
            && let Some(folder_id) = self.masonry_folder.clone()
        {
            let full_tree = Tree::new_ordered(&live_folders, &live_materials, None);
            let parent = live_folders
                .iter()
                .find(|f| f.id == folder_id)
                .and_then(|f| f.parent.clone())
                .filter(|pid| live_folders.iter().any(|x| &x.id == pid));
            let path = full_tree.path(&folder_id);
            children.push(
                div()
                    .id("library-masonry-back")
                    .min_h(px(30.0))
                    .px(px(8.0))
                    .py(px(4.0))
                    .mb(px(4.0))
                    .self_start()
                    .rounded(px(radius::SM))
                    .cursor_pointer()
                    .hover(move |st| st.bg(p.wash_hover()))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(5.0))
                    .font_role(Role::Structure)
                    .type_px(s.secondary, s.line_body)
                    .text_color(p.ink(3).solid())
                    .child(sand::icon(Icon::ChevronLeft, 11.0, p.ink(4).solid()))
                    .child(t(cx, keys::v5_files::LIBRARY_ROOT))
                    .child(div().text_color(p.ink(4).solid()).child("/"))
                    .child(div().text_color(p.ink(1).solid()).child(path))
                    .on_click(cx.listener(move |p, _: &ClickEvent, _, cx| {
                        p.set_masonry_folder(parent.clone(), cx);
                    }))
                    .into_any_element(),
            );
            let items = masonry_entries(&full_tree, Some(&folder_id), self.masonry_flatten_folders);
            if items.is_empty() {
                children.push(
                    EmptyState::new("library-folder-empty", t(cx, keys::v5_files::EMPTY))
                        .icon(Icon::Folder)
                        .into_any_element(),
                );
            } else {
                children.push(self.masonry_grid(
                    items,
                    active.as_deref(),
                    "dir",
                    width_plan,
                    window,
                    cx,
                ));
            }
        } else {
            let current = self.current_section(cx);
            if !current.is_empty() {
                children.push(Self::section_header(
                    "library-section-current",
                    t(cx, keys::v5_files::CURRENT_SECTION),
                    Some(current.len()),
                    self.current_collapsed,
                    window,
                    cx,
                    |p, cx| {
                        p.current_collapsed = !p.current_collapsed;
                        cx.notify();
                    },
                ));
                if !self.current_collapsed {
                    match self.view_mode {
                        ViewMode::List => {
                            for item in &current {
                                children.push(self.current_list_row(
                                    item,
                                    active.as_deref(),
                                    window,
                                    cx,
                                ));
                            }
                        }
                        ViewMode::Masonry => {
                            let mut cur_cards: Vec<MasonryEntry<'_>> = Vec::new();
                            for item in &current {
                                if let Some(m) =
                                    live_materials.iter().find(|m| m.id == item.asset_id)
                                {
                                    cur_cards.push(MasonryEntry::File(
                                        m,
                                        Some(item.module_name.clone().into()),
                                    ));
                                }
                            }
                            children.push(self.masonry_grid(
                                cur_cards,
                                active.as_deref(),
                                "cur",
                                width_plan,
                                window,
                                cx,
                            ));
                        }
                    }
                }

                children.push(div().h(px(rail.card_gap)).into_any_element());
                children.push(Self::section_header(
                    "library-section-other",
                    t(cx, keys::v5_files::OTHER_SECTION),
                    None,
                    self.other_collapsed,
                    window,
                    cx,
                    |p, cx| {
                        p.other_collapsed = !p.other_collapsed;
                        cx.notify();
                    },
                ));
                if !self.other_collapsed {
                    let pinned: HashSet<&str> =
                        current.iter().map(|c| c.asset_id.as_str()).collect();
                    let rest: HashSet<String> = live_materials
                        .iter()
                        .filter(|m| !pinned.contains(m.id.as_str()))
                        .map(|m| m.id.clone())
                        .collect();
                    let other_tree = Tree::new_ordered(&live_folders, &live_materials, Some(&rest));
                    match self.view_mode {
                        ViewMode::List => {
                            for entry in other_tree.entries(&self.collapsed, false) {
                                children.push(self.list_row(
                                    &entry,
                                    active.as_deref(),
                                    "other",
                                    window,
                                    cx,
                                ));
                            }
                        }
                        ViewMode::Masonry => {
                            let items =
                                masonry_entries(&other_tree, None, self.masonry_flatten_folders);
                            if !items.is_empty() {
                                children.push(self.masonry_grid(
                                    items,
                                    active.as_deref(),
                                    "other",
                                    width_plan,
                                    window,
                                    cx,
                                ));
                            }
                        }
                    }
                }
            } else {
                let full_tree = Tree::new_ordered(&live_folders, &live_materials, None);
                match self.view_mode {
                    ViewMode::List => {
                        let entries = full_tree.entries(&self.collapsed, false);
                        if entries.is_empty()
                            && trashed_folders.is_empty()
                            && trashed_assets.is_empty()
                        {
                            children.push(
                                EmptyState::new("library-empty", t(cx, keys::v5_files::EMPTY))
                                    .icon(Icon::LibCurio)
                                    .into_any_element(),
                            );
                        } else {
                            for entry in entries {
                                children.push(self.list_row(
                                    &entry,
                                    active.as_deref(),
                                    "main",
                                    window,
                                    cx,
                                ));
                            }
                        }
                    }
                    ViewMode::Masonry => {
                        let items = masonry_entries(&full_tree, None, self.masonry_flatten_folders);
                        if items.is_empty()
                            && trashed_folders.is_empty()
                            && trashed_assets.is_empty()
                        {
                            children.push(
                                EmptyState::new("library-empty", t(cx, keys::v5_files::EMPTY))
                                    .icon(Icon::LibCurio)
                                    .into_any_element(),
                            );
                        } else if !items.is_empty() {
                            children.push(self.masonry_grid(
                                items,
                                active.as_deref(),
                                "main",
                                width_plan,
                                window,
                                cx,
                            ));
                        }
                    }
                }
            }

            let trash_total = trashed_folders.len() + trashed_assets.len();
            if trash_total > 0 {
                children.push(div().h(px(rail.section_gap)).into_any_element());
                children.push(Self::section_header(
                    "library-section-trash",
                    t(cx, keys::v5_files::TRASH_SECTION),
                    Some(trash_total),
                    self.trash_collapsed,
                    window,
                    cx,
                    |p, cx| {
                        p.trash_collapsed = !p.trash_collapsed;
                        cx.notify();
                    },
                ));
                if !self.trash_collapsed {
                    for tf in &trashed_folders {
                        children.push(self.trashed_folder_row(tf, window, cx));
                    }
                    for ta in &trashed_assets {
                        children.push(self.trashed_asset_row(ta, window, cx));
                    }
                }
            }
        }

        let importing = (self.importing > 0).then(|| {
            div()
                .px(px(rail.pad_x))
                .py(px(rail.row_gap))
                .font_role(Role::Index)
                .type_px(s.caption, s.line_caption)
                .text_color(p.muted().solid())
                .child(t(cx, keys::material_editor::embed::IMPORTING))
        });

        let width_entity = cx.entity();
        let width_probe = canvas(
            move |bounds, _, cx| {
                let w = f32::from(bounds.size.width);
                if w > 40.0 {
                    width_entity.update(cx, |p, cx| {
                        let animating = p.pane_geometry.is_some_and(|g| !geom_is_settled(g));
                        if animating {
                            return;
                        }
                        let mut changed = false;
                        if (p.list_width - w).abs() > 0.5 {
                            p.list_width = w;
                            changed = true;
                        }
                        if p.last_settled_main_w
                            .is_none_or(|old| (old - w).abs() > 0.5)
                        {
                            p.last_settled_main_w = Some(w);
                        }
                        if changed {
                            cx.notify();
                        }
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        let wash = p.wash_accent();
        let ring = p.accent.alpha(0.55);

        self.hold_in_place(width_plan);
        let main = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .child(width_probe)
            .children(importing)
            .child(
                scroll_y("material-library-rows")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .track_scroll(&self.scroll)
                    .px(px(rail.pad_x))
                    .pt(px(rail.item_gap))
                    .pb(px(rail.pad_y))
                    .flex()
                    .flex_col()
                    .gap(px(rail.row_gap))
                    .rounded(px(radius::SM))
                    .border(px(surface::HAIRLINE))
                    .border_color(gpui::transparent_black())
                    .drag_over::<MaterialDrag>(move |st, _, _, _| st.bg(wash))
                    .on_drop(cx.listener(|p, drag: &MaterialDrag, _, cx| {
                        if drag.book != p.book_id() {
                            return;
                        }
                        let dest = p.masonry_folder.clone();
                        p.move_to(drag_selection(drag), dest, cx)
                    }))
                    .drag_over::<ExternalPaths>(move |st, _, _, _| st.bg(wash).border_color(ring))
                    .on_drop(cx.listener(|p, paths: &ExternalPaths, _, cx| {
                        let folder = p.target_folder();
                        p.import_paths(paths.paths().to_vec(), folder, cx)
                    }))
                    .children(children)
                    .child(
                        div()
                            .id("material-library-rest")
                            .flex_1()
                            .min_h(px(40.0))
                            .on_click(cx.listener(|p, _: &ClickEvent, window, cx| {
                                window.focus(&p.focus, cx);
                                if p.masonry_folder.is_none() {
                                    p.current_folder = None;
                                }
                                p.clear_selection(cx);
                            })),
                    ),
            )
            .into_any_element();

        let sheet = self
            .sheet_asset
            .clone()
            .zip(self.sheet_page.clone())
            .filter(|_| filled)
            .map(|(asset_id, page)| {
                let resize_panel = cx.entity();
                SideSheet {
                    ratio: self.sheet_width_ratio,
                    floor: SHEET_MIN_WIDTH,
                    sheet: self.render_sheet(&asset_id, page, window, cx),
                    on_drag: Rc::new(move |event: &DragMoveEvent<SheetResizeDrag>, _, cx| {
                        resize_panel.update(cx, |p, cx| p.resize_sheet(event, cx));
                    }),
                }
            });

        div()
            .id("material-library")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|p, _: &SelectAll, _, cx| p.select_all(cx)))
            .on_action(cx.listener(|p, _: &ClearSelection, _, cx| {
                if p.close_sheet(cx) {
                    return;
                }
                if !p.picker.selected.is_empty() {
                    p.clear_selection(cx);
                } else {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|p, _: &PasteFiles, _, cx| p.paste(cx)))
            .size_full()
            .child(with_side_sheet(main, sheet))
    }
}

pub struct LibraryHead {
    panel: Entity<LibraryPanel>,
    _sub: Subscription,
}

impl LibraryHead {
    pub fn new(panel: Entity<LibraryPanel>, cx: &mut Context<Self>) -> LibraryHead {
        let sub = cx.observe(&panel, |_, _, cx| cx.notify());
        LibraryHead { panel, _sub: sub }
    }
}

impl Render for LibraryHead {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let rail = theme.density.rail();
        let panel = self.panel.read(cx);
        let count = panel.live_count();
        let mode = panel.view_mode();
        let (toggle_enabled, toggle_selected) = panel.toggle_all_state();
        let toggle_label = t(
            cx,
            if toggle_selected {
                keys::v5_files::COLLAPSE_ALL
            } else {
                keys::v5_files::EXPAND_ALL
            },
        );
        let (toggle_view, toggle_all, folder, plus) = (
            self.panel.clone(),
            self.panel.clone(),
            self.panel.clone(),
            self.panel.clone(),
        );

        let view_toggle = Segmented::new(
            "library-view-mode",
            [
                t(cx, keys::v5_files::VIEW_LIST),
                t(cx, keys::v5_files::VIEW_MASONRY),
            ],
            if mode == ViewMode::List { 0 } else { 1 },
        )
        .pad_x(7.0)
        .shorter(2.0)
        .on_change(move |ix, _, cx| {
            let target = if ix == 0 {
                ViewMode::List
            } else {
                ViewMode::Masonry
            };
            toggle_view.update(cx, |p, cx| p.set_view_mode(target, cx));
        });

        let mut toggle_btn = PanelIconButton::new("library-toggle-all", Icon::ViewList)
            .label(toggle_label)
            .disabled(!toggle_enabled)
            .on_click(move |_, _, cx| {
                toggle_all.update(cx, |p, cx| {
                    if p.view_mode() == ViewMode::Masonry {
                        p.toggle_masonry_flatten_folders(cx);
                    } else {
                        p.collapse_or_expand_all(cx);
                    }
                })
            });
        if toggle_selected {
            toggle_btn = toggle_btn.accent();
        }
        let toggle_el = div()
            .debug_selector(|| "library-toggle-all".into())
            .flex_none()
            .child(toggle_btn);

        div()
            .size_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(rail.item_gap))
            .child(view_toggle)
            .child(div().flex_1())
            .child(
                div()
                    .font_role(Role::Index)
                    .tabular_nums()
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.ink(4).solid())
                    .child(tp(
                        cx,
                        keys::v5_files::ITEM_COUNT,
                        count as u64,
                        &[("count", &count)],
                    )),
            )
            .child(
                div()
                    .rounded(px(radius::SM))
                    .when(toggle_selected, |el| el.bg(p.wash_accent()))
                    .child(toggle_el),
            )
            .child(
                PanelIconButton::new("library-new-folder", Icon::FolderPlus)
                    .label(t(cx, keys::v5_files::NEW_FOLDER))
                    .on_click(move |_, _, cx| {
                        folder.update(cx, |p, cx| {
                            let parent = p.target_folder();
                            p.new_folder(parent, cx)
                        })
                    }),
            )
            .child(
                PanelIconButton::new("library-new", Icon::Plus)
                    .label(t(cx, keys::v5_files::ADD_FILES))
                    .on_click(move |_, _, cx| plus.update(cx, |p, cx| p.pick_files(cx))),
            )
    }
}

#[cfg(test)]
mod masonry_layout_tests {
    use dr_ui::components::{SHEET_MIN_WIDTH, side_sheet_width};

    use super::{
        MASONRY_MAX_COL_W, masonry_columns_and_width, masonry_columns_beside, masonry_pic_height,
    };

    #[test]
    fn masonry_adds_columns_and_caps_card_width() {
        for (width, expected_cols) in [
            (276.0_f32, 2),
            (300.0, 2),
            (480.0, 2),
            (800.0, 4),
            (1100.0, 6),
            (1300.0, 7),
            (2600.0, 10),
        ] {
            let (cols, col_w) = masonry_columns_and_width(width, 12.0, 6.0);
            assert_eq!(cols, expected_cols, "width {width}");
            assert!(
                col_w <= MASONRY_MAX_COL_W,
                "col_w at width {width} must stay capped at {MASONRY_MAX_COL_W}, got {col_w}"
            );
        }
        assert_eq!(
            masonry_columns_and_width(480.0, 12.0, 6.0).1,
            MASONRY_MAX_COL_W
        );
        assert_eq!(
            masonry_columns_and_width(2600.0, 12.0, 6.0).1,
            MASONRY_MAX_COL_W
        );
    }

    /// 2026-12-23 (the author: the cards shrank when the sheet opened though
    /// they had room; and then: they may change a little to fill what is left
    /// beside the sheet): fewer columns, filled to the edge, by cards near the
    /// size they are without it and seldom smaller.
    #[test]
    fn the_side_sheet_takes_columns_and_the_cards_fill_what_is_left() {
        for full in [900.0_f32, 1000.0, 1400.0, 1900.0, 2600.0] {
            let (all, card) = masonry_columns_and_width(full, 12.0, 6.0);
            assert_eq!(masonry_columns_beside(full, full, 12.0, 6.0), (all, card));
            for ratio in (26..62).map(|ratio| ratio as f32 / 100.0) {
                let main = full - side_sheet_width(full, ratio, SHEET_MIN_WIDTH);
                let (columns, beside) = masonry_columns_beside(main, full, 12.0, 6.0);
                assert!((1..all).contains(&columns), "{columns} of {all} in {main}");
                let used = columns as f32 * (beside + 6.0) - 6.0;
                assert!((used - (main - 24.0)).abs() < 0.1, "{used} fills {main}");
                assert!(
                    (0.85..1.3).contains(&(beside / card)),
                    "{card} → {beside} in {main} of {full}"
                );
            }
        }
        // The window of the author's report: eight columns, then five a hair
        // smaller, not four with a gap nearly a card wide.
        let (all, card) = masonry_columns_and_width(1440.0, 12.0, 18.0);
        let (columns, beside) = masonry_columns_beside(864.0, 1440.0, 12.0, 18.0);
        assert_eq!((all, columns), (8, 5));
        assert!(beside < card && beside > card * 0.95, "{card} → {beside}");
        // Narrower than one card: it gives way.
        assert_eq!(masonry_columns_beside(180.0, 2600.0, 12.0, 6.0), (1, 156.0));
    }

    #[test]
    fn masonry_pic_height_preserves_tall_and_wide_proportions() {
        assert_eq!(masonry_pic_height(160.0, 9.0 / 16.0), 90.0);
        assert_eq!(masonry_pic_height(160.0, 16.0 / 9.0), 284.0);
        assert_eq!(masonry_pic_height(160.0, 0.1), 52.0);
        assert_eq!(masonry_pic_height(160.0, 4.0), 360.0);
        assert_eq!(masonry_pic_height(100.0, 4.0), 240.0);
    }
}
