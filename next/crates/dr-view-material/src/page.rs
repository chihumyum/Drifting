//! An image or PDF material's page (the 0.1 client's `MaterialMediaPage`,
//! in its shell mode): on the desk, no sheet; the picture is the one raised
//! paper.
//!
//! - The head: the title and the description, edited in place (Enter or
//!   leaving saves the title; leaving saves the description).
//! - The stage: the picture fitted, zoomed with ⌘ + wheel, a pinch, the
//!   toolbar's − and + or ⌘= / ⌘-, back to fitted with the percentage, a
//!   double click or ⌘0; panned by dragging or the wheel once zoomed in.
//!   A PDF shows one page at a time, turned with the pager at the foot or
//!   ← / →, rendered again at the size it is shown at once the zoom settles.
//! - Region comments: 框选批注 in the toolbar, then a drag over the picture
//!   marks a rectangle and the comment composer comes up where the drag
//!   ended; saved, the comment marks that rectangle (on that PDF page). The
//!   rectangles are drawn as dry sand frames, faint at rest, stronger under
//!   the pointer, drawn round again when chosen, with the comment's number
//!   on a seal at the corner. Esc ends drawing.
//! - The column of the material's comments on the right (when there are
//!   any, or while drawing), in reading order, numbered like the seals:
//!   pointing at one lights its rectangle and the other way round;
//!   choosing one turns to its page.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

#[cfg(test)]
#[path = "page_v3_tests.rs"]
mod v3_tests;

use dr_doc::v3::CollectionV3 as Collection;
use dr_i18n::keys;
use dr_shell::book::Book;
use dr_shell::nav::{Open, Target as NavTarget};
use dr_shell::pages::{PageViewHost, UsageFlash};
use dr_shell::strings::Strings;
use dr_shell::{Workspace, t};
use dr_ui::Theme;
use dr_ui::components::overlay::{Layer, Place as OverlayPlace, float};
use dr_ui::components::{IconButton, scroll_y};
use dr_ui::fonts::{Role, weight};
use dr_ui::glass::{self, Ground, Kind as GlassKind, Mode, Spec, Tone};
use dr_ui::input::{FieldEvent, TextArea};
use dr_ui::sand::{self, Icon, KindMark, SandFrame, SandMask};
use dr_ui::style::DrStyled;
use dr_ui::tokens::color::Rgb;
use dr_ui::tokens::{Story, TypeScale, glass as g, radius, surface};
use dr_ui::touch;
use dr_view_review::v3::Target as ReviewTarget;
use dr_view_review::{CommentComposer, ComposerEvent, ReviewView};
use dr_workspace::commands::asset::{AssetRename, AssetRenameIn};
use dr_workspace::commands::v3::module::{In as ModuleIn, MediaPut, MediaPutIn};
use dr_workspace::commands::v3::types;
use dr_workspace::dto::Target;
use dr_workspace::{Actor, Workspace as Library, WsEvent};
use gpui::{
    AnyElement, App, AppContext, Bounds, BoxShadow, ClickEvent, Context, CursorStyle,
    DispatchPhase, ElementId, Entity, FocusHandle, Focusable, HitboxBehavior, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, PinchEvent, Pixels, Point, Render, ScrollEvent, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, TouchDragEvent, TouchPhase, WeakEntity,
    Window, anchored, canvas, deferred, div, img, point, prelude::FluentBuilder, px,
};

use crate::full::{self, Shows};
use crate::library_data::{self, ResolvedUsage, UsageChange};
use crate::media::{self, PdfDoc, Picture, Trouble};
use crate::regions::{self, Listed, UnitRect};
use crate::viewport::{self, Frame, STEP, Viewport, WHEEL_ZOOM};

/// The column of comments.
pub const COLUMN_WIDTH: f32 = 300.0;

/// How far a press on the lightbox may move and still be a click.
const CLICK_SLOP: f32 = 4.0;

/// The desk under the lightbox (the 0.1 client's `--paper-deep` at 96%).
const LIGHTBOX_DESK: f32 = 0.96;

/// Which picture a material holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    Image,
    Pdf,
}

impl MediaKind {
    pub fn parse(kind: &str) -> Option<MediaKind> {
        match kind {
            "image" => Some(MediaKind::Image),
            "pdf" => Some(MediaKind::Pdf),
            _ => None,
        }
    }
}

/// The picture, as far as it has come.
enum Media {
    Loading,
    Image(Picture),
    Pdf {
        doc: Arc<PdfDoc>,
        /// The page shown, from 0.
        page: usize,
        /// The last rendering: its page, its scale and the bitmap.
        shown: Option<(usize, f32, Picture)>,
    },
    Trouble(Trouble),
}

/// A drag on the stage.
#[derive(Clone, Copy, Debug)]
enum Gesture {
    /// Moving the zoomed picture: where the drag began and the pan then.
    Pan {
        from: Point<Pixels>,
        pan: (f32, f32),
    },
    /// Marking a rectangle, in fractions of the picture.
    Draw { from: (f32, f32), to: (f32, f32) },
}

pub struct MediaPage {
    id: String,
    kind: MediaKind,
    in_sheet: bool,
    /// The page over the whole window ([`MediaPage::open_lightbox`]).
    lightbox: bool,
    /// Where a press on the lightbox's stage began: let go there, it closes.
    press: Option<Point<Pixels>>,
    lib: Library,
    book_id: String,
    book: Rc<Book>,
    workspace: WeakEntity<Workspace>,
    focus: FocusHandle,
    media: Media,
    viewport: Viewport,
    /// The stage as laid out last (window coordinates).
    stage: Option<Bounds<Pixels>>,
    gesture: Option<Gesture>,
    drawing: bool,
    frame_scope: Option<dr_shell::FrameScope>,
    selected: Option<String>,
    /// The last jump to a comment followed here ([`Self::follow_jump`]).
    followed: u64,
    /// The comment whose rectangle or card the pointer is on.
    pointed: Option<String>,
    comments: Vec<Listed>,
    /// The Review view that draws the column's cards and does what they do
    /// (2026-12-17), under its own id.
    review: Option<Entity<ReviewView>>,
    review_id: String,
    composer: Option<(Entity<CommentComposer>, Point<Pixels>, Subscription)>,
    /// The rectangle being written about, drawn while the composer is up
    /// (its page: `None` on an image).
    pending: Option<(UnitRect, Option<u32>)>,
    title: Entity<TextArea>,
    description: Entity<TextArea>,
    /// What the fields were last given from the book (never the author's
    /// unsaved typing is replaced).
    shown_title: Option<String>,
    shown_description: Option<String>,
    dirty_title: bool,
    dirty_description: bool,
    saving_title: bool,
    saving_description: bool,
    title_error: Option<String>,
    description_error: Option<String>,
    /// The asset the picture was read from.
    asset: Option<String>,
    usages: Vec<ResolvedUsage>,
    usages_task: Option<Task<()>>,
    /// The book changed since `usages` was read: the next draw reads it
    /// again (a page behind another tab is not drawn and reads nothing).
    usages_wanted: bool,
    loading: Option<Task<()>>,
    rendering: Option<(usize, f32, Task<()>)>,
    reloading: Option<Task<()>>,
    _library: Option<dr_workspace::events::Subscription>,
    _subs: Vec<Subscription>,
}

impl Focusable for MediaPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// The sand of a comment (`--comment`) or a TODO (the fourth story colour
/// a little toward ink), as the Review cards have them.
fn kind_color(theme: &Theme, todo: bool) -> Rgb {
    let p = theme.palette;
    if todo {
        p.story(Story::S4).mix(p.ink(1), 0.16)
    } else {
        p.comment
    }
}

/// A stroke seed from the comment's id: a region keeps its stroke.
fn seed_of(id: &str) -> u32 {
    let mut hash: u32 = 2_166_136_261;
    for b in id.bytes() {
        hash = (hash ^ u32::from(b)).wrapping_mul(16_777_619);
    }
    hash
}

/// Turns a PDF's pages by so many.
pub(crate) type Turn = Rc<dyn Fn(i32, &mut Window, &mut App)>;

/// The pill that turns a PDF's pages: back, `page` (from 1) of `count`, on.
/// Its ids begin with `of`.
pub(crate) fn page_turner(
    of: &str,
    page: usize,
    count: usize,
    turn: Turn,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let (p, s) = (theme.palette, theme.scale);
    let id = |part: &str| SharedString::from(format!("{of}-{part}"));
    let (back, on) = (turn.clone(), turn);
    let pill = glass::glass_box(
        id("pager"),
        GlassKind::Surface,
        Mode::default(),
        false,
        Spec::new(Tone::Clear, (g::PILL_HEIGHT + 2.0 * g::TRAY_PADDING) / 2.0)
            .filled(p.page)
            .ground(glass::Ground::Uneven),
        window,
        cx,
    )
    .occlude()
    .flex()
    .flex_row()
    .items_center()
    .gap(px(2.0))
    .p(px(g::TRAY_PADDING))
    .rounded(px((g::PILL_HEIGHT + 2.0 * g::TRAY_PADDING) / 2.0))
    .bg(p.page.solid())
    .child(
        IconButton::new(id("page-back"), Icon::ChevronLeft)
            .in_tray()
            .disabled(page <= 1)
            .label(t(cx, keys::memo_material::preview::PREVIOUS_PAGE))
            .on_click(move |_, window, cx| back(-1, window, cx)),
    )
    .child(
        div()
            .min_w(px(44.0))
            .flex()
            .justify_center()
            .font_role(Role::Index)
            .type_px(s.caption, s.line_caption)
            .text_color(p.ink(2).solid())
            .child(format!("{page} / {count}")),
    )
    .child(
        IconButton::new(id("page-on"), Icon::ChevronRight)
            .in_tray()
            .disabled(page >= count)
            .label(t(cx, keys::memo_material::preview::NEXT_PAGE))
            .on_click(move |_, window, cx| on(1, window, cx)),
    );
    glass::surface(Ground::flat(p.page), pill).into_any_element()
}

impl MediaPage {
    pub fn new(
        id: String,
        kind: MediaKind,
        host: PageViewHost,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> MediaPage {
        let mut page = MediaPage::bare(id, kind, host, window, cx);
        page.subscribe(window, cx);
        page.sync_fields(window, cx);
        page.consume_frame_intent(cx);
        page.load(cx);
        page.reload_comments(cx);
        page.ensure_review(cx);
        let review_id = page.review_id.clone();
        page._subs
            .push(cx.on_release(move |_, cx| dr_view_review::forget(&review_id, cx)));
        page
    }

    fn bare(
        id: String,
        kind: MediaKind,
        host: PageViewHost,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> MediaPage {
        let untitled = dr_shell::hint(keys::top_timeline::untitled::LIBRARY_ITEM);
        let title = cx.new(|cx| {
            TextArea::new(
                ElementId::Name(format!("material-title-{id}").into()),
                window,
                cx,
            )
            .submit_on_enter()
            .placeholder(untitled)
        });
        let hint = dr_shell::hint(keys::material_editor::DESCRIPTION_PLACEHOLDER);
        let description = cx.new(|cx| {
            TextArea::new(
                ElementId::Name(format!("material-description-{id}").into()),
                window,
                cx,
            )
            .placeholder(hint)
        });
        MediaPage {
            id,
            kind,
            in_sheet: false,
            lightbox: false,
            press: None,
            lib: host.library,
            book_id: host.book_id,
            book: host.book,
            workspace: host.workspace,
            focus: cx.focus_handle(),
            media: Media::Loading,
            viewport: Viewport::FIT,
            stage: None,
            gesture: None,
            drawing: false,
            frame_scope: None,
            selected: None,
            followed: 0,
            pointed: None,
            comments: Vec::new(),
            review: None,
            review_id: format!("material-{}", cx.entity_id()),
            composer: None,
            pending: None,
            title,
            description,
            shown_title: None,
            shown_description: None,
            dirty_title: false,
            dirty_description: false,
            saving_title: false,
            saving_description: false,
            title_error: None,
            description_error: None,
            asset: None,
            usages: Vec::new(),
            usages_task: None,
            usages_wanted: false,
            loading: None,
            rendering: None,
            reloading: None,
            _library: None,
            _subs: Vec::new(),
        }
    }

    /// 2026-12-17 作者定 (D.md 1.2): the picture over the whole window, the
    /// 0.1 client's `LibraryItemPreview`. The same page drawn alone on the
    /// desk: zoomed, panned and turned as here, on the page shown here; no
    /// toolbar, rectangles or column. Esc, its close button or a click that
    /// does not drag closes it. On a phone it is [`crate::full`].
    pub fn open_lightbox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if touch::is_phone(cx) {
            self.open_full(window, cx);
            return;
        }
        let host = PageViewHost {
            workspace: self.workspace.clone(),
            library: self.lib.clone(),
            book_id: self.book_id.clone(),
            book: self.book.clone(),
        };
        let (id, kind) = (self.id.clone(), self.kind);
        let media = match &self.media {
            Media::Loading => None,
            Media::Image(picture) => Some(Media::Image(picture.clone())),
            Media::Pdf { doc, page, shown } => Some(Media::Pdf {
                doc: doc.clone(),
                page: *page,
                shown: shown.clone(),
            }),
            Media::Trouble(trouble) => Some(Media::Trouble(trouble.clone())),
        };
        let lightbox = cx.new(|cx| {
            let mut page = MediaPage::bare(id, kind, host, window, cx);
            page.lightbox = true;
            match media {
                Some(media) => page.media = media,
                None => page.load(cx),
            }
            window.focus(&page.focus, cx);
            page
        });
        dr_shell::dialogs::show_in(window.window_handle(), cx, lightbox.into());
    }

    /// The picture over a phone's whole window, once there is one.
    fn open_full(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (shows, first) = match &self.media {
            Media::Image(picture) => (Shows::Picture(picture.clone()), 0),
            Media::Pdf { doc, page, .. } => (Shows::Pdf(doc.clone()), *page),
            _ => return,
        };
        let name = self
            .info()
            .map(|m| m.title.clone())
            .filter(|title| !title.is_empty())
            .map_or_else(
                || t(cx, keys::top_timeline::untitled::LIBRARY_ITEM),
                Into::into,
            );
        full::open(cx.weak_entity(), name, shows, first, window, cx);
    }

    /// Whether this is the page over the whole window.
    pub fn is_lightbox(&self) -> bool {
        self.lightbox
    }

    fn close_lightbox(&mut self, cx: &mut Context<Self>) {
        if self.lightbox {
            let id = cx.entity_id();
            dr_shell::dialogs::hide(cx, id);
        }
    }

    /// The Review view drawing the column's cards: the Review tab's card,
    /// its source card and actions, editing in place (2026-12-17 作者定).
    fn ensure_review(&mut self, cx: &mut Context<Self>) {
        let strings = Strings::get(cx);
        let (locale, platform) = (strings.locale(), strings.platform());
        let page = cx.weak_entity();
        let open: dr_view_review::v3_panel::Open = Rc::new(move |target, window, cx| {
            let Some(page) = page.upgrade() else {
                return;
            };
            let (here, ws) = {
                let p = page.read(cx);
                (p.is_here(&target), p.workspace.clone())
            };
            if here {
                if let Some(jump) = dr_view_review::ReviewFocus::get(cx).jump {
                    page.update(cx, |p, cx| p.select(&jump.comment, cx));
                }
            } else if let (Some(target), Some(ws)) = (nav_target(&target), ws.upgrade()) {
                ws.update(cx, |ws, cx| ws.open_review_target(target, window, cx));
            }
        });
        let book = self.book.clone();
        let marks: dr_view_review::v3_panel::Marks =
            Rc::new(move |target| nav_target(target).map(|t| book.mark(&t).0));
        let Some(review) = dr_view_review::v3_panel::ensure(
            &self.review_id,
            &self.book_id,
            Some(ReviewTarget::Material(self.id.clone())),
            locale,
            platform,
            open,
            marks,
            cx,
        ) else {
            return;
        };
        if self.review.is_none() {
            self._subs.push(cx.observe(&review, |_, _, cx| cx.notify()));
            let ws = self.workspace.clone();
            let open_agent: dr_view_review::v3_panel::OpenAgent =
                Rc::new(move |request, window, cx| {
                    ws.update(cx, |ws, cx| {
                        let pane = ws.right.panes.focused;
                        ws.open_companion_for_comment(pane, request, window, cx);
                    })
                    .ok();
                });
            dr_view_review::v3_panel::set_open_agent(&self.review_id, Some(open_agent), cx);
            self.review = Some(review);
        }
    }

    /// Whether a card's link or jump leads to this material (the comment
    /// is chosen here then; anything else opens as the Review tab opens it).
    fn is_here(&self, target: &ReviewTarget) -> bool {
        let asset = self.info().and_then(|m| m.asset.clone());
        matches!(target, ReviewTarget::Material(id) if *id == self.id || Some(id) == asset.as_ref())
    }

    /// The Review view drawing the column's cards (`None` before the shell
    /// has a Review hub), and its id.
    pub fn review(&self) -> Option<&Entity<ReviewView>> {
        self.review.as_ref()
    }

    pub fn review_id(&self) -> &str {
        &self.review_id
    }

    fn consume_frame_intent(&mut self, cx: &mut Context<Self>) {
        let asset_key = self
            .info()
            .and_then(|m| m.asset.clone())
            .unwrap_or_else(|| self.id.clone());
        if let Some(scope) = dr_shell::take_frame_intent(&asset_key, cx) {
            self.frame_scope = Some(scope);
            self.drawing = true;
        }
    }

    /// The material's id.
    pub fn material(&self) -> &str {
        &self.id
    }

    pub fn kind(&self) -> MediaKind {
        self.kind
    }

    /// Marks this page as embedded inside a right temporary editor sheet so
    /// the header omits the full-window titlebar clearance.
    pub fn in_sheet(mut self, in_sheet: bool) -> Self {
        self.in_sheet = in_sheet;
        self
    }

    /// Places in the book using this file (`用在` chips in the viewer header).
    pub fn usages(&self) -> &[ResolvedUsage] {
        &self.usages
    }

    fn info(&self) -> Option<&dr_shell::book::MaterialInfo> {
        self.book.material_info(&self.id)
    }

    fn subscribe(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = cx.subscribe_in(&self.title, window, |page, field, e, window, cx| match e {
            FieldEvent::Submitted(_) => window.focus(&page.focus, cx),
            FieldEvent::Cancelled => {
                let stored = page.info().map(|m| m.title.clone()).unwrap_or_default();
                field.update(cx, |f, cx| f.set_text(stored, cx));
                page.dirty_title = false;
                page.title_error = None;
                window.focus(&page.focus, cx);
            }
            FieldEvent::Blurred => {
                let text = field.read(cx).text();
                page.save_title(text, cx);
            }
            FieldEvent::Changed(_) => page.dirty_title = page.book.v3().is_some(),
        });
        let description = cx.subscribe_in(
            &self.description,
            window,
            |page, field, e, window, cx| match e {
                FieldEvent::Submitted(_) => window.focus(&page.focus, cx),
                FieldEvent::Cancelled => {
                    let stored = page
                        .info()
                        .map(|m| m.description.clone())
                        .unwrap_or_default();
                    field.update(cx, |f, cx| f.set_text(stored, cx));
                    page.dirty_description = false;
                    page.description_error = None;
                    window.focus(&page.focus, cx);
                }
                FieldEvent::Blurred => {
                    let text = field.read(cx).text();
                    page.save_description(text, cx);
                }
                FieldEvent::Changed(_) => page.dirty_description = page.book.v3().is_some(),
            },
        );
        self._subs.push(title);
        self._subs.push(description);
        let jumps = cx.observe_global::<dr_shell::ReviewFocus>(|page, cx| page.follow_jump(cx));
        self._subs.push(jumps);
        // The shell reads the book again after every change: titles,
        // descriptions and assets come from there.
        if let Some(ws) = self.workspace.upgrade() {
            self._subs
                .push(cx.observe_in(&ws, window, |page, ws, window, cx| {
                    let book = ws.read(cx).book.clone();
                    if !Rc::ptr_eq(&book, &page.book) {
                        page.book = book;
                        page.sync_fields(window, cx);
                        if page.info().and_then(|m| m.asset.clone()) != page.asset {
                            page.load(cx);
                        }
                        page.want_usages(cx);
                    }
                }));
        }
        // Comments and usages change on F3's bus.
        let (usages_tx, mut usages) = futures::channel::mpsc::unbounded();
        let (comments_tx, mut comments) = futures::channel::mpsc::unbounded::<()>();
        let (files_tx, mut files) = futures::channel::mpsc::unbounded::<String>();
        let book = self.book_id.clone();
        self._library = Some(self.lib.subscribe(move |e| {
            if let WsEvent::Local(c) = e
                && c.table == dr_store::asset::FILE_TABLE
            {
                let _ = files_tx.unbounded_send(c.key.clone());
            }
            if let Some(change) = UsageChange::of(e, &book) {
                let _ = usages_tx.unbounded_send(change);
            }
            if let WsEvent::Book(b) = e
                && b.book.as_str() == book
                && b.changes
                    .iter()
                    .any(|c| c.collection == Collection::Comments)
            {
                let _ = comments_tx.unbounded_send(());
            }
        }));
        cx.spawn(async move |this, cx| {
            let executor = cx.background_executor().clone();
            while library_data::next_usage_change(&mut usages, &executor).await {
                if this.update(cx, |page, cx| page.want_usages(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        // A file of this page's went or came back.
        cx.spawn(async move |this, cx| {
            use futures::StreamExt as _;
            while let Some(asset) = files.next().await {
                let read = this.update(cx, |page, cx| {
                    if page.asset.as_deref() == Some(asset.as_str()) {
                        page.load(cx);
                    }
                });
                if read.is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            use futures::StreamExt as _;
            while comments.next().await.is_some() {
                while comments.try_recv().is_ok() {}
                if this
                    .update(cx, |page, cx| page.reload_comments(cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    /// Has the usages read again when the page is next drawn: now, when it
    /// shows.
    fn want_usages(&mut self, cx: &mut Context<Self>) {
        self.usages_wanted = true;
        cx.notify();
    }

    /// Puts the stored title and description in fields the author is not
    /// typing in.
    fn sync_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = self.info().cloned() else {
            return;
        };
        let typing = |f: &Entity<TextArea>, window: &Window, cx: &App| {
            f.read(cx).focus_handle(cx).is_focused(window)
        };
        if self.shown_title.as_deref() != Some(m.title.as_str())
            && !typing(&self.title, window, cx)
            && !self.dirty_title
            && !self.saving_title
        {
            self.title
                .update(cx, |f, cx| f.set_text(m.title.clone(), cx));
            self.shown_title = Some(m.title.clone());
        }
        if self.shown_description.as_deref() != Some(m.description.as_str())
            && !typing(&self.description, window, cx)
            && !self.dirty_description
            && !self.saving_description
        {
            self.description
                .update(cx, |f, cx| f.set_text(m.description.clone(), cx));
            self.shown_description = Some(m.description.clone());
        }
    }

    fn update_media(
        &mut self,
        title: Option<String>,
        description: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(current) = self.info().cloned() else {
            return;
        };
        let Some(asset) = current.asset.clone() else {
            return;
        };
        // A media item's name is its entry's title and its description the
        // item's caption; a file only in the asset library has its own name
        // and no description.
        let place = current.entry.clone().zip(current.module.clone());
        let description = description.filter(|_| place.is_some());
        if title.is_none() && description.is_none() {
            return;
        }
        let lib = self.lib.clone();
        let book = self.book_id.clone();
        let item_id = self.id.clone();
        let pos = current.pos.clone();
        if title.is_some() {
            self.saving_title = true;
            self.dirty_title = true;
            self.title_error = None;
            self.title.update(cx, |f, cx| f.set_disabled(true, cx));
        }
        if description.is_some() {
            self.saving_description = true;
            self.dirty_description = true;
            self.description_error = None;
            self.description
                .update(cx, |f, cx| f.set_disabled(true, cx));
        }
        let title_to_save = title.clone();
        let desc_to_save = description.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if let Some(t) = title_to_save {
                        lib.run::<AssetRename>(
                            &Actor::User,
                            AssetRenameIn {
                                book: book.clone(),
                                id: asset.clone(),
                                name: t,
                            },
                        )?;
                    }
                    if let (Some(c), Some((entry, module))) = (desc_to_save, place) {
                        lib.run::<MediaPut>(
                            &Actor::User,
                            MediaPutIn {
                                target: ModuleIn {
                                    book,
                                    entry,
                                    module,
                                },
                                item: types::MediaItem {
                                    id: item_id,
                                    asset,
                                    caption: c,
                                    pos,
                                    missing: false,
                                },
                            },
                        )?;
                    }
                    Ok::<(), dr_workspace::WsError>(())
                })
                .await;
            this.update(cx, |page, cx| {
                if let Some(title) = title {
                    page.saving_title = false;
                    page.title.update(cx, |f, cx| f.set_disabled(false, cx));
                    match &result {
                        Ok(_) => {
                            page.shown_title = Some(title.clone());
                            page.dirty_title = page.title.read(cx).text().trim() != title;
                        }
                        Err(e) => page.title_error = Some(e.to_string()),
                    }
                }
                if let Some(description) = description {
                    page.saving_description = false;
                    page.description
                        .update(cx, |f, cx| f.set_disabled(false, cx));
                    match &result {
                        Ok(_) => {
                            page.shown_description = Some(description.clone());
                            page.dirty_description =
                                page.description.read(cx).text() != description;
                        }
                        Err(e) => page.description_error = Some(e.to_string()),
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn save_title(&mut self, text: String, cx: &mut Context<Self>) {
        if self.saving_title {
            return;
        }
        let title = text.trim().to_owned();
        let stored = self.info().map(|m| m.title.clone()).unwrap_or_default();
        if title.is_empty() || title == stored {
            if title == stored {
                self.dirty_title = false;
                self.title_error = None;
            }
            return;
        }
        self.update_media(Some(title), None, cx);
    }

    fn save_description(&mut self, text: String, cx: &mut Context<Self>) {
        if self.saving_description {
            return;
        }
        let stored = self
            .info()
            .map(|m| m.description.clone())
            .unwrap_or_default();
        if text.trim() == stored.trim() {
            self.dirty_description = false;
            self.description_error = None;
            return;
        }
        self.update_media(None, Some(text), cx);
    }

    // The picture.

    /// Reads and decodes the picture (an image) or opens the PDF, off the
    /// main thread.
    fn load(&mut self, cx: &mut Context<Self>) {
        self.asset = self.info().and_then(|m| m.asset.clone());
        let Some(asset) = self.asset.clone() else {
            self.media = Media::Trouble(Trouble::Missing);
            self.reload_usages(cx);
            return;
        };
        self.media = Media::Loading;
        self.rendering = None;
        let (lib, book, kind) = (self.lib.clone(), self.book_id.clone(), self.kind);
        let untitled_label = t(cx, keys::common::UNTITLED).to_string();
        let task = cx.background_executor().spawn(async move {
            let store = lib.library();
            let media = match kind {
                MediaKind::Image => {
                    // A HEIC, HEIF or AVIF without its copies gets them now.
                    if let Err(e) = crate::import::make_missing_copies(store, &asset) {
                        log::info!("material: {asset}: no display copy or thumbnail: {e}");
                    }
                    media::read_image(store, &asset)
                        .and_then(|bytes| media::decode_image(&bytes))
                        .map(Media::Image)
                }
                MediaKind::Pdf => {
                    media::read_pdf(store, &asset)
                        .and_then(PdfDoc::open)
                        .map(|doc| Media::Pdf {
                            doc: Arc::new(doc),
                            page: 0,
                            shown: None,
                        })
                }
            };
            let media = media.map_err(|trouble| match trouble {
                Trouble::Missing if library_data::over_sync_limit(&lib, &book, &asset) => {
                    Trouble::NotSynced
                }
                trouble => trouble,
            });
            let usages = library_data::load_asset_usages(&lib, &book, &asset, &untitled_label);
            (media, usages)
        });
        self.loading = Some(cx.spawn(async move |this, cx| {
            let (media, usages) = task.await;
            this.update(cx, |page, cx| {
                if page.usages.is_empty() != usages.is_empty() || page.usages.len() != usages.len()
                {
                    page.stage = None;
                }
                page.media = media.unwrap_or_else(Media::Trouble);
                page.usages = usages;
                page.viewport = Viewport::FIT;
                page.loading = None;
                page.follow_jump(cx);
                cx.notify();
            })
            .ok();
        }));
    }

    /// Whether the picture is there to draw on.
    pub fn ready(&self) -> bool {
        if self.stage.is_none() || self.usages_task.is_some() || self.rendering.is_some() {
            return false;
        }
        match &self.media {
            Media::Image(_) => true,
            Media::Pdf { shown, page, .. } => shown
                .as_ref()
                .is_some_and(|(p, s, _)| *p == *page && *s > 0.0),
            _ => false,
        }
    }

    /// The PDF's pages (1 for an image, 0 while loading).
    pub fn page_count(&self) -> usize {
        match &self.media {
            Media::Image(_) => 1,
            Media::Pdf { doc, .. } => doc.pages.len(),
            _ => 0,
        }
    }

    /// The page shown, from 1 (`None` on an image).
    pub fn page(&self) -> Option<u32> {
        match &self.media {
            Media::Pdf { page, .. } => Some(*page as u32 + 1),
            _ => None,
        }
    }

    pub fn viewport(&self) -> Viewport {
        self.viewport
    }

    pub fn drawing(&self) -> bool {
        self.drawing
    }

    pub fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    pub fn comments(&self) -> &[Listed] {
        &self.comments
    }

    pub fn composer(&self) -> Option<&Entity<CommentComposer>> {
        self.composer.as_ref().map(|c| &c.0)
    }

    /// The comment whose rectangle or card the pointer is on.
    pub fn pointed(&self) -> Option<&str> {
        self.pointed.as_deref()
    }

    /// Why there is no picture, if there is not.
    pub fn trouble(&self) -> Option<&Trouble> {
        match &self.media {
            Media::Trouble(t) => Some(t),
            _ => None,
        }
    }

    /// The stage's top left corner in the window, as laid out last.
    pub fn stage_origin(&self) -> Option<(f32, f32)> {
        self.stage
            .map(|b| (f32::from(b.origin.x), f32::from(b.origin.y)))
    }

    /// The pixels of the PDF page shown, as rendered (`None` on an image
    /// or before the page is rendered).
    pub fn rendered_size(&self) -> Option<(u32, u32)> {
        match &self.media {
            Media::Pdf {
                page,
                shown: Some((p, _, picture)),
                ..
            } if p == page => Some((picture.width, picture.height)),
            _ => None,
        }
    }

    /// The picture's size before fitting (pixels; points for a page).
    fn natural(&self) -> Option<(f32, f32)> {
        match &self.media {
            Media::Image(p) => Some((p.width as f32, p.height as f32)),
            Media::Pdf { doc, page, .. } => doc.pages.get(*page).copied(),
            _ => None,
        }
    }

    fn stage_size(&self) -> Option<(f32, f32)> {
        self.stage
            .map(|b| (f32::from(b.size.width), f32::from(b.size.height)))
    }

    /// Where the picture is fitted and centred: the stage less the
    /// toolbar's band (and the pager's, with pages to turn).
    fn area(&self) -> Option<Frame> {
        Some(viewport::area(self.stage_size()?, self.page_count() > 1))
    }

    fn fitted(&self) -> Option<(f32, f32)> {
        let (natural, area) = (self.natural()?, self.area()?);
        let room = (area.w, area.h);
        Some(match self.kind {
            MediaKind::Image => viewport::fit_image(natural, room),
            MediaKind::Pdf => viewport::fit_page(natural, room),
        })
    }

    /// Where the picture lies on the stage (stage coordinates).
    pub fn frame(&self) -> Option<Frame> {
        let (fitted, area) = (self.fitted()?, self.area()?);
        Some(self.viewport.frame(fitted, area))
    }

    fn local(&self, at: Point<Pixels>) -> Option<(f32, f32)> {
        let stage = self.stage?;
        Some((
            f32::from(at.x - stage.origin.x),
            f32::from(at.y - stage.origin.y),
        ))
    }

    fn set_viewport(&mut self, v: Viewport, cx: &mut Context<Self>) {
        let v = match (self.fitted(), self.area()) {
            (Some(f), Some(a)) => v.kept(f, a),
            _ => v,
        };
        if v != self.viewport {
            self.viewport = v;
            cx.notify();
        }
    }

    /// Zooms by `factor` about a window point (the picture's centre when
    /// `None`).
    pub fn zoom_by(&mut self, factor: f32, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let anchor = match (at.and_then(|a| self.local(a)), self.area()) {
            (Some((x, y)), Some(area)) => {
                let (cx_, cy_) = area.centre();
                (x - cx_, y - cy_)
            }
            _ => (0.0, 0.0),
        };
        let v = self.viewport.zoom_by(factor, anchor);
        self.set_viewport(v, cx);
    }

    pub fn reset_zoom(&mut self, cx: &mut Context<Self>) {
        self.set_viewport(Viewport::FIT, cx);
    }

    pub fn pan_by(&mut self, dx: f32, dy: f32, cx: &mut Context<Self>) {
        let v = self.viewport.pan_by(dx, dy);
        self.set_viewport(v, cx);
    }

    /// Turns to page `page` (from 1) of a PDF, preserving the author's zoom level.
    pub fn turn_to(&mut self, page: u32, cx: &mut Context<Self>) {
        let count = self.page_count();
        if let Media::Pdf { page: shown, .. } = &mut self.media {
            let to = (page.max(1) as usize - 1).min(count.saturating_sub(1));
            if to != *shown {
                *shown = to;
                let kept_zoom = Viewport {
                    pan_x: 0.0,
                    pan_y: 0.0,
                    ..self.viewport
                };
                self.gesture = None;
                self.set_viewport(kept_zoom, cx);
                cx.notify();
            }
        }
    }

    fn turn_by(&mut self, step: i32, cx: &mut Context<Self>) {
        if let Some(page) = self.page() {
            let to = (page as i32 + step).max(1) as u32;
            self.turn_to(to, cx);
        }
    }

    /// Renders the PDF page shown at the size it is shown at, when the
    /// last rendering is another page or too far off; after a short wait,
    /// so a zoom gesture renders once it settles.
    fn keep_rendered(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(frame) = self.frame() else {
            return;
        };
        let Media::Pdf { doc, page, shown } = &self.media else {
            return;
        };
        let (doc, page) = (doc.clone(), *page);
        let Some(size) = doc.pages.get(page).copied() else {
            return;
        };
        let want = viewport::render_scale(size, (frame.w, frame.h), window.scale_factor());
        let current = shown
            .as_ref()
            .is_some_and(|(p, s, _)| *p == page && !viewport::needs_rerender(*s, want));
        if current {
            return;
        }
        if let Some((p, s, _)) = &self.rendering
            && *p == page
            && !viewport::needs_rerender(*s, want)
        {
            return;
        }
        // A new page or resized stage renders at once; a new zoom after the gesture rests.
        let wait = if shown
            .as_ref()
            .is_some_and(|(p, s, _)| *p == page && *s > 0.0)
        {
            Duration::from_millis(120)
        } else {
            Duration::ZERO
        };
        let task = cx.spawn(async move |this, cx| {
            if !wait.is_zero() {
                cx.background_executor().timer(wait).await;
            }
            let rendered = cx
                .background_executor()
                .spawn(async move { doc.render(page, want) })
                .await;
            this.update(cx, |p, cx| {
                p.rendering = None;
                match rendered {
                    Ok(picture) => {
                        if let Media::Pdf { shown, .. } = &mut p.media {
                            *shown = Some((page, want, picture));
                        }
                    }
                    Err(trouble) => {
                        log::warn!("material: page {}: {trouble:?}", page + 1);
                        p.media = Media::Trouble(trouble);
                    }
                }
                cx.notify();
            })
            .ok();
        });
        self.rendering = Some((page, want, task));
    }

    // Drawing and pointing.

    pub fn set_drawing(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.drawing != on {
            self.drawing = on;
            if !on {
                self.frame_scope = None;
                if matches!(self.gesture, Some(Gesture::Draw { .. })) {
                    self.gesture = None;
                }
            }
            cx.notify();
        }
    }

    /// A point of the picture (fractions) under a window point.
    fn unit_at(&self, at: Point<Pixels>) -> Option<(f32, f32)> {
        let (local, frame) = (self.local(at)?, self.frame()?);
        Some(viewport::to_unit(local, frame))
    }

    fn region_at(&self, at: Point<Pixels>) -> Option<&Listed> {
        let unit = self.unit_at(at)?;
        regions::hit(&self.comments, self.page(), unit)
    }

    fn stage_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        if self.lightbox {
            self.press = Some(e.position);
            if self.viewport.zoomed() {
                self.gesture = Some(Gesture::Pan {
                    from: e.position,
                    pan: (self.viewport.pan_x, self.viewport.pan_y),
                });
                cx.notify();
            }
            return;
        }
        let Some(frame) = self.frame() else {
            return;
        };
        if self.drawing {
            if let Some(local) = self.local(e.position)
                && frame.contains(local)
            {
                let at = viewport::to_unit(local, frame);
                self.gesture = Some(Gesture::Draw { from: at, to: at });
                cx.notify();
            }
            return;
        }
        if e.click_count >= 2 {
            self.reset_zoom(cx);
            return;
        }
        if let Some(id) = self.region_at(e.position).map(|l| l.item.id.clone()) {
            self.select(&id, cx);
            dr_shell::ReviewFocus::point_prose(vec![id], cx);
            return;
        }
        // A finger's tap on the picture: over the whole window.
        if touch::is_phone(cx)
            && self
                .local(e.position)
                .is_some_and(|local| frame.contains(local))
        {
            self.open_full(window, cx);
            return;
        }
        if self.viewport.zoomed() {
            self.gesture = Some(Gesture::Pan {
                from: e.position,
                pan: (self.viewport.pan_x, self.viewport.pan_y),
            });
            cx.notify();
        }
    }

    /// A finger on the stage while drawing: it drags the rectangle out.
    /// Whether it was taken.
    fn finger_draws(
        &mut self,
        e: &TouchDragEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let drawn = matches!(self.gesture, Some(Gesture::Draw { .. }));
        match e.phase {
            TouchPhase::Started => {
                let from = self
                    .drawing
                    .then(|| self.frame().zip(self.local(e.start_position)))
                    .flatten()
                    .filter(|(frame, local)| frame.contains(*local))
                    .map(|(frame, local)| viewport::to_unit(local, frame));
                let Some(from) = from else {
                    return false;
                };
                self.gesture = Some(Gesture::Draw { from, to: from });
                cx.notify();
                true
            }
            TouchPhase::Moved if drawn => {
                self.gesture_move(e.position, cx);
                true
            }
            TouchPhase::Ended if drawn => {
                self.gesture_end(e.position, window, cx);
                touch::stop_coasting(window, cx);
                true
            }
            TouchPhase::Cancelled if drawn => {
                self.gesture = None;
                cx.notify();
                true
            }
            _ => false,
        }
    }

    fn gesture_move(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        match self.gesture {
            Some(Gesture::Pan { from, pan }) => {
                let v = Viewport {
                    pan_x: pan.0 + f32::from(at.x - from.x),
                    pan_y: pan.1 + f32::from(at.y - from.y),
                    ..self.viewport
                };
                self.set_viewport(v, cx);
            }
            Some(Gesture::Draw { from, .. }) => {
                if let Some(to) = self.unit_at(at) {
                    self.gesture = Some(Gesture::Draw { from, to });
                    cx.notify();
                }
            }
            None => {}
        }
    }

    fn gesture_end(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(from) = self.press.take() {
            let moved = f32::from((at.x - from.x).abs()).max(f32::from((at.y - from.y).abs()));
            if moved < CLICK_SLOP {
                self.gesture = None;
                self.close_lightbox(cx);
                return;
            }
        }
        let Some(gesture) = self.gesture.take() else {
            return;
        };
        cx.notify();
        if let Gesture::Draw { from, .. } = gesture {
            let to = self.unit_at(at).unwrap_or(from);
            let rect = UnitRect::between(from, to);
            if let Some(region) = rect.region(self.page()) {
                self.compose(region, at, window, cx);
            }
        }
    }

    /// The composer for a rectangle just drawn, its corner where the drag
    /// ended.
    pub fn compose(
        &mut self,
        region: dr_workspace::dto::Region,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let locale = Strings::get(cx).locale();
        let (entry_id, module_id) = self
            .info()
            .map(|m| (m.entry.clone(), m.module.clone()))
            .unwrap_or((None, None));
        let asset = self
            .info()
            .and_then(|m| m.asset.clone())
            .unwrap_or_else(|| self.id.clone());
        // An item of an entry's media module: on that entry's module. A file
        // only in the asset library: straight on the file (a region, no
        // module).
        let (target, module_id) = match (entry_id, module_id) {
            (Some(entry), Some(module)) => (
                Target {
                    kind: "entry".into(),
                    id: entry,
                },
                Some(module),
            ),
            _ => (
                Target {
                    kind: "asset".into(),
                    id: asset.clone(),
                },
                None,
            ),
        };
        let (lib, book) = (self.lib.clone(), self.book_id.clone());
        let at = point(at.x + px(8.0), at.y + px(8.0));
        let scope = self.frame_scope.clone();
        let region_for_composer = region;
        let view = cx.new(|cx| match scope {
            Some(dr_shell::FrameScope::Embed {
                entry,
                module,
                embed,
                ..
            }) => CommentComposer::for_part(
                lib,
                book,
                entry,
                module,
                dr_workspace::dto::CommentPartDto::Embed {
                    embed,
                    region: Some(region_for_composer),
                },
                at,
                locale,
                window,
                cx,
            ),
            Some(dr_shell::FrameScope::Media {
                entry,
                module,
                asset,
            }) => CommentComposer::for_region(
                lib,
                book,
                Target {
                    kind: "entry".into(),
                    id: entry,
                },
                Some(module),
                asset,
                region_for_composer,
                at,
                locale,
                window,
                cx,
            ),
            Some(dr_shell::FrameScope::Asset { asset }) => CommentComposer::for_asset(
                lib,
                book,
                asset,
                Some(region_for_composer),
                at,
                locale,
                window,
                cx,
            ),
            None => CommentComposer::for_region(
                lib,
                book,
                target,
                module_id,
                asset,
                region_for_composer,
                at,
                locale,
                window,
                cx,
            ),
        });
        if let Some(name) = self.info().map(|m| m.title.clone()) {
            view.update(cx, |c, _| c.set_quote(name));
        }
        let sub = cx.subscribe_in(&view, window, |page, _, e: &ComposerEvent, window, cx| {
            match e {
                ComposerEvent::Saved(id) => {
                    page.selected = Some(id.clone());
                    page.drawing = false;
                    page.frame_scope = None;
                }
                ComposerEvent::Done => {
                    page.composer = None;
                    page.pending = None;
                    window.focus(&page.focus, cx);
                }
                ComposerEvent::Agent(words) => {
                    let words = words.clone();
                    if let Some(shell) = window.root::<dr_shell::Workspace>().flatten() {
                        shell.update(cx, |ws, cx| ws.give_agent_words(words, window, cx));
                    }
                }
            }
            cx.notify();
        });
        self.composer = Some((view, at, sub));
        self.pending = Some((UnitRect::of(&region), region.page));
        cx.notify();
    }

    /// Drops the composer without writing.
    pub fn close_composer(&mut self, cx: &mut Context<Self>) {
        self.pending = None;
        if self.composer.take().is_some() {
            cx.notify();
        }
    }

    fn point_at(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let id = self.region_at(at).map(|l| l.item.id.clone());
        self.point(id, cx);
    }

    fn point(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        if self.pointed != id {
            self.pointed = id.clone();
            dr_shell::ReviewFocus::point_prose(id.into_iter().collect(), cx);
            cx.notify();
        }
    }

    /// Chooses a comment: its rectangle is drawn round again and its page
    /// turned to.
    pub fn select(&mut self, id: &str, cx: &mut Context<Self>) {
        let page = self
            .comments
            .iter()
            .find(|l| l.item.id == id)
            .and_then(Listed::page);
        if let Some(page) = page {
            self.turn_to(page, cx);
        }
        self.selected = Some(id.to_owned());
        // Its card is lit as chosen too; deferred, since a card's own link
        // can lead here while the Review view is being updated.
        if let Some(review) = self.review.clone() {
            let id = id.to_owned();
            cx.defer(move |cx| review.update(cx, |v, cx| v.choose(&id, cx)));
        }
        cx.notify();
    }

    /// Follows a jump to a comment on this file, from the Review tab or a
    /// mention, once the file and its comments are read: a page just opened
    /// for it has neither. A comment on a copy in some prose is followed
    /// there.
    fn follow_jump(&mut self, cx: &mut Context<Self>) {
        let Some(jump) = dr_shell::ReviewFocus::get(cx)
            .jump
            .filter(|j| j.serial != self.followed)
        else {
            return;
        };
        let here = |l: &Listed| {
            l.item.id == jump.comment
                && !matches!(l.asset_place(), regions::AssetPlace::Embed { .. })
        };
        if self.page_count() == 0 || !self.comments.iter().any(here) {
            return;
        }
        self.followed = jump.serial;
        self.select(&jump.comment, cx);
        // Over: the file opened again later opens at its start.
        dr_shell::ReviewFocus::settle(&jump.comment, cx);
    }

    fn wheel(&mut self, e: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let delta = e.delta.pixel_delta(px(16.0));
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        if e.modifiers.platform || e.modifiers.control {
            self.zoom_by((dy * WHEEL_ZOOM).exp(), Some(e.position), cx);
            cx.stop_propagation();
        } else if self.viewport.zoomed() {
            self.pan_by(dx, dy, cx);
            cx.stop_propagation();
        }
    }

    fn pinch(&mut self, e: &PinchEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.zoom_by(1.0 + e.delta, Some(e.position), cx);
        cx.stop_propagation();
    }

    /// Two fingers on a phone: about what is between them, which goes along
    /// with them.
    fn pinched(&mut self, e: touch::Pinch, cx: &mut Context<Self>) {
        self.zoom_by(e.by, Some(e.from), cx);
        let along = e.to - e.from;
        self.pan_by(along.x.into(), along.y.into(), cx);
    }

    fn key_down(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        let command = k.modifiers.platform || k.modifiers.control;
        match (k.key.as_str(), command) {
            ("left", false) if self.kind == MediaKind::Pdf => self.turn_by(-1, cx),
            ("right", false) if self.kind == MediaKind::Pdf => self.turn_by(1, cx),
            ("escape", false) if self.drawing => self.set_drawing(false, cx),
            ("=" | "+", true) => self.zoom_by(STEP, None, cx),
            ("-", true) => self.zoom_by(1.0 / STEP, None, cx),
            ("0", true) => self.reset_zoom(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    // Comments.

    fn reload_usages(&mut self, cx: &mut Context<Self>) {
        self.usages_wanted = false;
        let asset = self
            .info()
            .and_then(|m| m.asset.clone())
            .unwrap_or_else(|| self.id.clone());
        let (lib, book) = (self.lib.clone(), self.book_id.clone());
        let untitled_label = t(cx, keys::common::UNTITLED).to_string();
        let task = cx.background_executor().spawn(async move {
            library_data::load_asset_usages(&lib, &book, &asset, &untitled_label)
        });
        self.usages_task = Some(cx.spawn(async move |this, cx| {
            let usages = task.await;
            this.update(cx, |page, cx| {
                page.usages = usages;
                page.usages_task = None;
                cx.notify();
            })
            .ok();
        }));
    }

    pub fn jump_to_usage(&mut self, usage: &ResolvedUsage, cx: &mut Context<Self>) {
        let Ok(id) = usage.entry_id.parse() else {
            return;
        };
        let module = usage.module_id.as_deref().and_then(|m| m.parse().ok());
        UsageFlash::trigger(usage.flash_keys.clone(), cx);
        if let Some(ws) = self.workspace.upgrade() {
            ws.update(cx, |ws, cx| {
                ws.open(NavTarget::Entry { id, module }, Open::KEEP, cx);
            });
        }
    }

    fn reload_comments(&mut self, cx: &mut Context<Self>) {
        let id = self
            .info()
            .and_then(|m| m.asset.clone())
            .unwrap_or_else(|| self.id.clone());
        let place = self
            .info()
            .and_then(|m| m.entry.clone().zip(m.module.clone()));
        let (lib, book) = (self.lib.clone(), self.book_id.clone());
        let task = cx.background_executor().spawn(async move {
            dr_view_review::v3::load(&lib, &book)
                .map(|snapshot| {
                    let cards: Vec<_> = snapshot.items.iter().map(|i| i.card()).collect();
                    if let Some((e, m)) = &place {
                        regions::listed(&cards, &id, Some((e.as_str(), m.as_str())))
                    } else {
                        let embed_assets = matching_embed_assets(&lib, &cards, &id);
                        regions::listed_for_asset_library(&cards, &id, &embed_assets)
                    }
                })
                .unwrap_or_default()
        });
        self.reloading = Some(cx.spawn(async move |this, cx| {
            let comments = task.await;
            this.update(cx, |page, cx| {
                page.comments = comments;
                page.reloading = None;
                page.follow_jump(cx);
                cx.notify();
            })
            .ok();
        }));
    }

    // Drawing the page.

    fn head(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let has_description = self
            .info()
            .is_some_and(|m| m.entry.is_some() && m.module.is_some());
        let this = cx.entity();
        let usages_row = (!self.usages.is_empty()).then(|| {
            let mut row = div()
                .id("material-page-usages")
                .pt(px(4.0))
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .font_role(Role::Index)
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.ink(4).solid())
                        .child(t(cx, keys::v5_files::USED_IN)),
                );
            for (i, u) in self.usages.iter().cloned().enumerate() {
                let jump = this.clone();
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
                    Some(c) => KindMark::new(("material-usage-mark", i), mark_kind).color(c),
                    None => KindMark::new(("material-usage-mark", i), mark_kind),
                };
                let module_name = u.module_name.clone();
                let entry_title = u.entry_title.clone();
                row = row.child(
                    div()
                        .id(("material-page-usage", i))
                        .h(px(24.0))
                        .px(px(8.0))
                        .rounded_full()
                        .border(px(surface::HAIRLINE))
                        .border_color(p.hairline())
                        .bg(p.page.alpha(0.65))
                        .hover(move |st| st.bg(p.page.solid()).border_color(p.ink(3).alpha(0.35)))
                        .cursor_pointer()
                        .role(gpui::Role::Button)
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(5.0))
                        .child(mark)
                        .child(
                            div()
                                .font_role(Role::Ui)
                                .type_px(s.caption, s.line_caption)
                                .text_color(p.ink(2).solid())
                                .child(entry_title),
                        )
                        .when(!module_name.is_empty(), |d| {
                            d.child(
                                div()
                                    .font_role(Role::Index)
                                    .type_px(s.caption - 0.5, s.line_caption)
                                    .text_color(p.ink(4).solid())
                                    .child(format!("· {module_name}")),
                            )
                        })
                        .on_click(move |_, _, cx| {
                            let u = u.clone();
                            jump.update(cx, |p, cx| p.jump_to_usage(&u, cx));
                        }),
                );
            }
            row
        });
        div()
            .flex_none()
            .px(px(if self.in_sheet { 16.0 } else { 28.0 }))
            .pt(px(if self.in_sheet {
                12.0
            } else if touch::is_phone(cx) {
                touch::head(cx) + dr_shell::v3::page::PHONE_TOP
            } else {
                dr_shell::workspace::TITLEBAR_HEIGHT + 12.0
            }))
            .pb(px(6.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                div()
                    .debug_selector(|| "material-title".into())
                    .font_role(Role::Prose)
                    .type_px(s.title, s.line_title)
                    .weight(weight::MEDIUM)
                    .text_color(p.ink(1).solid())
                    .when(theme.touch() && !self.in_sheet, |el| {
                        el.pr(px(dr_shell::workspace::phone::TITLE_CLEAR))
                    })
                    .child(self.title.clone()),
            )
            .when(has_description, |d| {
                d.child(
                    div()
                        .max_w(px(560.0))
                        .font_role(Role::Prose)
                        .type_px(s.secondary, s.line_body)
                        .text_color(p.ink(2).solid())
                        .child(self.description.clone()),
                )
            })
            .children(usages_row)
            .children(
                (self.title_error.is_some() || self.description_error.is_some()).then(|| {
                    div()
                        .text_color(p.danger.solid())
                        .child(t(cx, keys::common::SAVE_FAILED))
                }),
            )
    }

    fn toolbar(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let this = cx.entity();
        let (draw, out, reset, zin, full) = (
            this.clone(),
            this.clone(),
            this.clone(),
            this.clone(),
            this.clone(),
        );
        let drawing = self.drawing;
        let label = if drawing {
            keys::material_editor::regions::STOP_DRAWING
        } else {
            keys::material_editor::regions::DRAW
        };
        let percent = format!("{}%", (self.viewport.scale * 100.0).round());
        let pill = glass::glass_box(
            "material-toolbar",
            GlassKind::Surface,
            Mode::default(),
            false,
            Spec::new(Tone::Clear, (g::PILL_HEIGHT + 2.0 * g::TRAY_PADDING) / 2.0)
                .filled(p.page)
                .ground(glass::Ground::Uneven),
            window,
            cx,
        )
        .occlude()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.0))
        .p(px(g::TRAY_PADDING))
        .rounded(px((g::PILL_HEIGHT + 2.0 * g::TRAY_PADDING) / 2.0))
        .bg(p.page.solid())
        .child(
            IconButton::new("material-draw", Icon::CommentPlus)
                .in_tray()
                .selected(drawing)
                .label(t(cx, label))
                .on_click(move |_, _, cx| draw.update(cx, |p, cx| p.set_drawing(!p.drawing, cx))),
        )
        .child(
            IconButton::new("material-zoom-out", Icon::Minus)
                .in_tray()
                .label(t(cx, keys::material_editor::ZOOM_OUT))
                .on_click(move |_, _, cx| out.update(cx, |p, cx| p.zoom_by(1.0 / STEP, None, cx))),
        )
        .child(
            div()
                .id("material-zoom-reset")
                .min_w(px(46.0))
                .h(px(g::ROUND))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .font_role(Role::Index)
                .type_px(s.caption, s.line_caption)
                .text_color(p.ink(2).solid())
                .role(gpui::Role::Button)
                .aria_label(t(cx, keys::material_editor::ZOOM_RESET))
                .child(percent)
                .on_click(move |_: &ClickEvent, _, cx| reset.update(cx, |p, cx| p.reset_zoom(cx))),
        )
        .child(
            IconButton::new("material-zoom-in", Icon::Plus)
                .in_tray()
                .label(t(cx, keys::material_editor::ZOOM_IN))
                .on_click(move |_, _, cx| zin.update(cx, |p, cx| p.zoom_by(STEP, None, cx))),
        )
        // 2026-12-17 作者定: its own sign (the window's), since the four
        // corners are 框一块写批注's.
        .child(
            IconButton::new("material-fullscreen", Icon::WindowMax)
                .in_tray()
                .label(t(cx, keys::memo_material::preview::FULLSCREEN))
                .on_click(move |_, window, cx| {
                    full.update(cx, |p, cx| p.open_lightbox(window, cx))
                }),
        );
        div()
            .debug_selector(|| "material-tools".into())
            .absolute()
            .top(px(12.0))
            .right(px(14.0))
            .flex()
            .flex_col()
            .items_end()
            .gap(px(6.0))
            .when(theme.touch(), |el| el.occlude())
            .child(glass::surface(Ground::flat(p.page), pill))
            .when(drawing, |d| {
                d.child(
                    // A little of the page under the words: the picture may
                    // reach under them (X-r5and-1).
                    div()
                        .debug_selector(|| "material-draw-hint".into())
                        .px(px(6.0))
                        .rounded(px(4.0))
                        .bg(p.page.alpha(0.85))
                        .font_role(Role::Ui)
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.muted().solid())
                        .child(t(cx, keys::material_editor::regions::DRAW_HINT)),
                )
            })
    }

    fn pager(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (page, count) = (self.page()?, self.page_count());
        if count <= 1 {
            return None;
        }
        let this = cx.entity();
        let turn = Rc::new(move |step, _: &mut Window, cx: &mut App| {
            this.update(cx, |p, cx| p.turn_by(step, cx));
        });
        Some(
            div()
                .absolute()
                .bottom(px(16.0))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(page_turner(
                    "material",
                    page as usize,
                    count,
                    turn,
                    window,
                    cx,
                ))
                .into_any_element(),
        )
    }

    /// The line on the stage while there is no picture.
    fn message(&self, cx: &App) -> Option<SharedString> {
        use keys::memo_material::preview as k;
        let pdf = self.kind == MediaKind::Pdf;
        Some(match &self.media {
            Media::Loading if pdf => t(cx, k::LOADING_PDF),
            Media::Loading => t(cx, k::LOADING),
            Media::Trouble(Trouble::OpenPdf(_)) => t(cx, k::OPEN_PDF_FAILED),
            Media::Trouble(Trouble::LockedPdf) => t(cx, keys::v5_files::LOCKED_PDF),
            Media::Trouble(Trouble::RenderPdf(_)) => t(cx, k::RENDER_PDF_FAILED),
            Media::Trouble(Trouble::NotSynced) if dr_shell::sync::status(cx).hosted_enabled => {
                t(cx, keys::v5_files::KEPT_ELSEWHERE)
            }
            Media::Trouble(_) if pdf => t(cx, k::NO_PDF),
            Media::Trouble(_) => t(cx, k::NO_IMAGE),
            _ => return None,
        })
    }

    /// The picture as it is drawn now: the bitmap, if any (a PDF page not
    /// rendered yet shows white paper).
    fn bitmap(&self) -> Option<Picture> {
        match &self.media {
            Media::Image(p) => Some(p.clone()),
            Media::Pdf {
                page,
                shown: Some((p, _, picture)),
                ..
            } if p == page => Some(picture.clone()),
            _ => None,
        }
    }

    fn stage(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let this = cx.entity();
        let measure = this.clone();
        let (moves, ups) = (this.clone(), this.clone());
        // The stage is measured as it is laid out; its size fits the
        // picture on the next frame.
        let phone = theme.touch();
        let finger = this.clone();
        let probe = canvas(
            move |bounds, window, cx| {
                measure.update(cx, |page, cx| {
                    let resized = page.stage.is_some_and(|old| old.size != bounds.size);
                    if page.stage != Some(bounds) {
                        page.stage = Some(bounds);
                        if resized {
                            page.rendering = None;
                            if let Media::Pdf {
                                shown: Some((_, scale, _)),
                                ..
                            } = &mut page.media
                            {
                                *scale = 0.0;
                            }
                        }
                        cx.notify();
                    }
                });
                phone.then(|| window.insert_hitbox(bounds, HitboxBehavior::Normal))
            },
            move |_, hitbox, window, _| {
                // A finger draws the rectangle before it can move the page.
                if let Some(hitbox) = hitbox {
                    window.on_mouse_event(move |e: &TouchDragEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble
                            && (e.phase != TouchPhase::Started || hitbox.is_hovered(window))
                            && finger.update(cx, |page, cx| page.finger_draws(e, window, cx))
                        {
                            window.prevent_default();
                            cx.stop_propagation();
                        }
                    });
                }
                // Install before mouse-down: a full drag can arrive in one
                // frame. Inactive gestures are no-ops; active ones continue
                // outside the stage.
                let moves = moves.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble {
                        moves.update(cx, |page, cx| page.gesture_move(e.position, cx));
                    }
                });
                let ups = ups.clone();
                window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble && e.button == MouseButton::Left {
                        ups.update(cx, |page, cx| page.gesture_end(e.position, window, cx));
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        let cursor = match self.gesture {
            _ if self.drawing => CursorStyle::Crosshair,
            Some(Gesture::Pan { .. }) => CursorStyle::ClosedHand,
            _ if self.pointed.is_some() => CursorStyle::PointingHand,
            _ if self.viewport.zoomed() => CursorStyle::OpenHand,
            _ => CursorStyle::Arrow,
        };
        let mut stage = div()
            .id("material-stage")
            .relative()
            .flex_1()
            .min_w_0()
            .map(|el| {
                if phone {
                    el.w_full().min_h_0()
                } else {
                    el.h_full()
                }
            })
            .overflow_hidden()
            .cursor(cursor)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::stage_down))
            .on_mouse_move(cx.listener(|page, e: &MouseMoveEvent, _, cx| {
                if page.gesture.is_none() {
                    page.point_at(e.position, cx);
                }
            }))
            .on_hover(cx.listener(|page, hovered: &bool, _, cx| {
                if !hovered && page.gesture.is_none() {
                    page.point(None, cx);
                }
            }))
            .on_scroll(cx.listener(Self::wheel))
            // On a phone `pinches` hears of two fingers.
            .when(!phone, |el| el.on_pinch(cx.listener(Self::pinch)))
            .when(phone, |el| {
                let two = cx.weak_entity();
                el.child(touch::pinches("material-stage", move |e, _, cx| {
                    two.update(cx, |page, cx| page.pinched(e, cx)).ok();
                }))
            })
            .child(probe)
            // Moving a picture larger than the stage is not a push on the
            // paper.
            .when(phone && self.viewport.zoomed(), |el| {
                el.child(touch::pans_sideways())
            });

        if let Some(frame) = self.frame() {
            let lightbox = self.lightbox;
            let (edge, fall) = p.page_shadow;
            let shadow = vec![
                BoxShadow {
                    color: p.shadow_ink.alpha(edge),
                    offset: point(px(0.0), px(0.0)),
                    blur_radius: px(0.0),
                    spread_radius: px(1.0),
                    inset: false,
                },
                BoxShadow {
                    color: p.shadow_ink.alpha(fall),
                    offset: point(px(0.0), px(2.0)),
                    blur_radius: px(14.0),
                    spread_radius: px(0.0),
                    inset: false,
                },
            ];
            let mut sheet = div()
                .absolute()
                .left(px(frame.x))
                .top(px(frame.y))
                .w(px(frame.w))
                .h(px(frame.h))
                .rounded(px(radius::SM))
                .when(!lightbox, |d| d.shadow(shadow))
                .when(self.kind == MediaKind::Pdf, |d| d.bg(gpui::white()));
            if let Some(picture) = self.bitmap() {
                sheet = sheet.child(img(picture.image).size_full().rounded(px(radius::SM)));
            }
            stage = stage.child(sheet);
            if !lightbox {
                stage = stage.children(self.marks(frame, window, cx));
            }
            // The rectangle being dragged out, or being written about.
            let draft = match (self.gesture, &self.pending) {
                (Some(Gesture::Draw { from, to }), _) => Some(UnitRect::between(from, to)),
                (_, Some((r, page))) if *page == self.page() => Some(*r),
                _ => None,
            };
            if let Some(r) = draft {
                let c = kind_color(&theme, false);
                stage = stage.child(
                    div()
                        .absolute()
                        .left(px(frame.x + r.x * frame.w))
                        .top(px(frame.y + r.y * frame.h))
                        .w(px(r.w * frame.w))
                        .h(px(r.h * frame.h))
                        .border(px(surface::INDICATOR))
                        .border_dashed()
                        .border_color(c.alpha(0.7))
                        .bg(c.alpha(0.08)),
                );
            }
        }
        if let Some(line) = self.message(cx) {
            stage = stage.child(
                div()
                    .absolute()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .font_role(Role::Ui)
                    .type_px(s.body, s.line_body)
                    .text_color(p.ink(3).solid())
                    .child(line),
            );
        }
        stage
            .when(!self.lightbox, |d| d.child(self.toolbar(window, cx)))
            .children(self.pager(window, cx))
    }

    /// The lightbox: the stage over the whole window on the desk, its close
    /// button at the corner.
    fn render_lightbox(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let viewport = window.viewport_size();
        let this = cx.entity();
        let close = div()
            .absolute()
            .top(px(16.0))
            .right(px(16.0))
            .occlude()
            .child(
                IconButton::new("material-lightbox-close", Icon::Close)
                    .floating()
                    .label(t(cx, keys::common::CLOSE))
                    .on_click(move |_, _, cx| this.update(cx, |p, cx| p.close_lightbox(cx))),
            );
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_0()
            .track_focus(&self.focus)
            .key_context("MaterialLightbox")
            .on_action(cx.listener(|p, _: &dr_shell::actions::Dismiss, _, cx| p.close_lightbox(cx)))
            .on_key_down(cx.listener(Self::key_down))
            .child(float(
                OverlayPlace::Center,
                Layer::Dialog,
                glass::surface(
                    Ground::flat(p.desk),
                    div()
                        .id("material-lightbox")
                        .debug_selector(|| "material-lightbox".into())
                        .w(viewport.width)
                        .h(viewport.height)
                        .bg(p.desk.alpha(LIGHTBOX_DESK))
                        .occlude()
                        .relative()
                        .flex()
                        .child(self.stage(window, cx))
                        .child(close),
                ),
            ))
            .into_any_element()
    }

    /// The rectangles of the comments on the picture shown, each a dry
    /// frame with its number on a seal.
    fn marks(&self, frame: Frame, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let page = self.page();
        self.comments
            .iter()
            .filter(|l| l.region().is_some_and(|r| r.page == page))
            .map(|l| {
                let r = UnitRect::of(l.region().expect("filtered"));
                let id = &l.item.id;
                let selected = self.selected.as_deref() == Some(id);
                let pointed = self.pointed.as_deref() == Some(id);
                let rest = match (l.resolved(), pointed) {
                    (false, false) => 0.5,
                    (false, true) => 0.8,
                    (true, false) => 0.28,
                    (true, true) => 0.5,
                };
                let color = kind_color(&theme, l.todo());
                div()
                    .absolute()
                    .left(px(frame.x + r.x * frame.w))
                    .top(px(frame.y + r.y * frame.h))
                    .w(px(r.w * frame.w))
                    .h(px(r.h * frame.h))
                    .child(
                        SandFrame::new(
                            ElementId::Name(format!("material-region-{id}").into()),
                            selected,
                        )
                        .color(color)
                        .rest(rest)
                        .seed(seed_of(id)),
                    )
                    .child(div().absolute().top(px(-9.0)).left(px(-9.0)).child(seal(
                        l.number,
                        color,
                        l.resolved(),
                        p.page,
                        theme.scale,
                    )))
                    .into_any_element()
            })
            .collect()
    }

    fn column(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let list = scroll_y("material-comments")
            .role(gpui::Role::List)
            .aria_label(t(cx, keys::material_editor::regions::LIST_LABEL))
            .size_full()
            .p(px(10.0))
            .flex()
            .flex_col()
            .gap(px(8.0));
        let column = div()
            .debug_selector(|| "material-comments".into())
            .flex_none()
            .map(|el| {
                if theme.touch() {
                    // Under the picture.
                    el.w_full()
                        .h(gpui::relative(0.42))
                        .border_t(px(surface::HAIRLINE))
                } else {
                    el.w(px(COLUMN_WIDTH))
                        .h_full()
                        .border_l(px(surface::HAIRLINE))
                }
            })
            .border_color(p.local_hairline());
        let review = self.review.clone().filter(|_| !self.comments.is_empty());
        let Some(review) = review else {
            return column
                .child(
                    list.child(
                        div()
                            .px(px(4.0))
                            .py(px(12.0))
                            .font_role(Role::Ui)
                            .type_px(s.secondary, s.line_body)
                            .text_color(p.ink(4).solid())
                            .child(t(cx, keys::material_editor::regions::EMPTY)),
                    ),
                )
                .into_any_element();
        };
        // In an entry's media module, the comments in reading order; a file
        // only in the asset library groups them: those on the file, then
        // each entry's.
        let mut sections: Vec<(Option<AnyElement>, Vec<&Listed>)> = Vec::new();
        if self.info().and_then(|m| m.entry.as_ref()).is_some() {
            sections.push((None, self.comments.iter().collect()));
        } else {
            let mut direct = Vec::new();
            let mut entries: Vec<(String, Vec<&Listed>)> = Vec::new();
            for l in &self.comments {
                match l.asset_place() {
                    regions::AssetPlace::Direct => direct.push(l),
                    regions::AssetPlace::Media { entry, .. }
                    | regions::AssetPlace::Embed { entry, .. } => {
                        match entries.iter_mut().find(|(e, _)| *e == entry) {
                            Some((_, bucket)) => bucket.push(l),
                            None => entries.push((entry, vec![l])),
                        }
                    }
                }
            }
            if !direct.is_empty() {
                sections.push((Some(self.file_header(window, cx)), direct));
            }
            for (entry, bucket) in entries {
                sections.push((Some(self.entry_header(&entry, window, cx)), bucket));
            }
        }
        let this = cx.entity();
        let cards = review.update(cx, |v, cx| {
            v.host(window, cx, |v, window, cx| {
                let mut list = list;
                let mut order = Vec::new();
                for (header, bucket) in sections {
                    list = list.children(header);
                    for l in bucket {
                        order.push(l.item.id.clone());
                        list = list.child(self.card(v, l, &this, window, cx));
                    }
                }
                (list.into_any_element(), order)
            })
        });
        column.child(cards).into_any_element()
    }

    fn file_title(&self, cx: &App) -> String {
        self.info()
            .map(|m| m.title.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| t(cx, keys::common::UNTITLED).to_string())
    }

    fn file_header(&self, window: &Window, cx: &App) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let icon = match self.kind {
            MediaKind::Pdf => Icon::FileText,
            MediaKind::Image => Icon::Image,
        };
        div()
            .px(px(4.0))
            .pt(px(2.0))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .child(dr_ui::sand::icon(icon, 13.0, p.ink(3).solid()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .font_role(Role::Structure)
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.ink(2).solid())
                    .child(self.file_title(cx)),
            )
            .into_any_element()
    }

    fn entry_header(&self, entry: &str, window: &Window, cx: &App) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let nav_target = dr_shell::nav::Target::from_key(&format!("entry:{entry}"));
        let (mark, color) = nav_target
            .as_ref()
            .map(|t| self.book.mark(t))
            .unwrap_or((dr_ui::sand::Kind::Element, None));
        let mut kind_mark = dr_ui::sand::KindMark::new(
            ElementId::Name(format!("material-place-mark-{entry}").into()),
            mark,
        );
        if let Some(c) = color {
            kind_mark = kind_mark.color(c);
        }
        let entry_title = self
            .book
            .v3()
            .and_then(|b| b.entry(entry))
            .map(|e| e.title.clone())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| t(cx, keys::common::UNTITLED).to_string());
        div()
            .px(px(4.0))
            .pt(px(4.0))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .child(kind_mark)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .font_role(Role::Structure)
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.ink(2).solid())
                    .child(entry_title),
            )
            .into_any_element()
    }

    /// Navigation target when jumping from comment `l`'s `→` arrow (`None` for
    /// comments directly on this standalone file).
    pub fn jump_target(&self, l: &Listed) -> Option<dr_shell::nav::Target> {
        match l.asset_place() {
            regions::AssetPlace::Direct => None,
            regions::AssetPlace::Media { entry, module }
            | regions::AssetPlace::Embed { entry, module, .. } => {
                dr_shell::nav::Target::from_key(&format!("entry:{entry}/{module}"))
            }
        }
    }

    /// Navigates to comment `id`'s entry/module place and triggers its sand
    /// highlight, leaving the Review sidebar untouched (`v5-tracks.md:457`).
    pub fn jump_comment(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> Option<dr_shell::nav::Target> {
        let l = self.comments.iter().find(|c| c.item.id == id)?;
        let target = self.jump_target(l)?;
        dr_view_review::ReviewFocus::jump(id, cx);
        if let Some(ws) = self.workspace.upgrade() {
            let nav_target = target.clone();
            ws.update(cx, |ws, cx| {
                ws.open(nav_target, dr_shell::nav::Open::KEEP, cx);
            });
        }
        Some(target)
    }

    /// Comment `l` in the column: its seal and the arrow to where the
    /// material is used above the Review tab's card, which does the rest
    /// (2026-12-17 作者定: the 0.1 client's column, a meta row over
    /// `ReviewItemCard`).
    fn card(
        &self,
        review: &ReviewView,
        l: &Listed,
        page: &Entity<Self>,
        window: &mut Window,
        cx: &mut Context<ReviewView>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let id = l.item.id.clone();
        let eid = |part: &str| ElementId::Name(format!("material-card-{part}-{id}").into());
        let seal = l.region().is_some().then(|| {
            seal(
                l.number,
                kind_color(&theme, l.todo()),
                l.resolved(),
                p.page,
                s,
            )
        });
        let jump = self.jump_target(l).map(|_| {
            let (page, id) = (page.clone(), id.clone());
            div()
                .id(eid("jump"))
                .size(px(20.0))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(3.0))
                .cursor_pointer()
                .role(gpui::Role::Button)
                .aria_label(t(cx, keys::v3_review::JUMP_TO_PLACE))
                .hover(|st| st.bg(p.wash_hover()))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    page.update(cx, |pg, cx| pg.jump_comment(&id, cx));
                })
                .child(dr_ui::sand::icon(
                    Icon::ArrowForward,
                    12.0,
                    p.ink(3).solid(),
                ))
        });
        let meta = (seal.is_some() || jump.is_some()).then(|| {
            div()
                .px(px(2.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .children(seal)
                .child(div().flex_1())
                .children(jump)
        });
        let (hover, choose) = (page.clone(), page.clone());
        let (c_hover, c_choose) = (id.clone(), id.clone());
        div()
            .id(eid("wrap"))
            .w_full()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .on_hover(move |hovered: &bool, _, cx| {
                let id = hovered.then(|| c_hover.clone());
                hover.update(cx, |p, cx| p.point(id, cx));
            })
            .on_click(move |_: &ClickEvent, _, cx| {
                choose.update(cx, |p, cx| p.select(&c_choose, cx));
            })
            .children(meta)
            .child(review.render_card(&l.item, l.resolved(), window, cx))
            .into_any_element()
    }
}

/// A Review target as the shell's.
fn nav_target(target: &ReviewTarget) -> Option<NavTarget> {
    Some(match target {
        ReviewTarget::Entry { id, module } => NavTarget::Entry {
            id: id.parse().ok()?,
            module: module.as_deref().map(str::parse).transpose().ok()?,
        },
        ReviewTarget::Material(id) => NavTarget::Material(id.parse().ok()?),
    })
}

/// A comment's number on a sand seal (`.material-seal`): the paper's colour
/// on a blob of its sand.
fn seal(number: usize, color: Rgb, faded: bool, paper: Rgb, scale: TypeScale) -> impl IntoElement {
    // Its own colour, not lifted for the dark desk: a seal sits on the
    // picture as often as on the desk.
    div()
        .relative()
        .min_w(px(18.0))
        .min_h(px(18.0))
        .px(px(4.0))
        .flex()
        .items_center()
        .justify_center()
        .when(faded, |d| d.opacity(0.5))
        .child(
            gpui::svg()
                .absolute()
                .top(px(-2.0))
                .left(px(-1.0))
                .right(px(-1.0))
                .bottom(px(-2.0))
                .path(SandMask::Blob2.shared_path())
                .text_color(color.alpha(0.9)),
        )
        .child(
            div()
                .relative()
                .font_role(Role::Index)
                .type_px(scale.micro, scale.line_micro)
                .weight(weight::SEMIBOLD)
                .text_color(paper.solid())
                .child(number.to_string()),
        )
}

fn matching_embed_assets(
    lib: &Library,
    cards: &[dr_workspace::dto::CommentInfo],
    want_asset: &str,
) -> std::collections::HashSet<(String, String, String)> {
    let mut pairs = std::collections::HashSet::new();
    for c in cards {
        if let (Some(t), Some(module), Some(dr_workspace::dto::CommentPartDto::Embed { .. })) =
            (&c.target, &c.module, &c.part)
            && t.kind == "entry"
        {
            pairs.insert((t.id.clone(), module.clone()));
        }
    }
    let mut out = std::collections::HashSet::new();
    for (entry, module) in pairs {
        let Ok(eid) = dr_model::id::EntryId::parse(&entry) else {
            continue;
        };
        let Ok(mid) = dr_model::id::ModuleId::parse(&module) else {
            continue;
        };
        let doc_id = dr_model::DocId::Body(dr_model::id::BodyDocId::new(eid, mid));
        let name = doc_id.to_string();
        if lib.library().doc_info(&name).ok().flatten().is_none() {
            continue;
        }
        let Ok(handle) = lib.library().open_doc(&name, dr_store::OpenDoc::Existing) else {
            continue;
        };
        let want = want_asset.to_owned();
        if let Ok(found) = handle.read(move |doc| {
            let mut hits = Vec::new();
            if let Ok(prose) = dr_doc::prose::BorrowedProse::new(doc, &doc_id) {
                let pv = prose.view();
                for (_, em_id) in pv.embed_refs() {
                    if let Some(dr_doc::prose::EmbedView::Asset {
                        asset: Some(aid), ..
                    }) = pv.embed(&em_id)
                        && aid.as_str() == want
                    {
                        hits.push((entry.clone(), module.clone(), em_id.to_string()));
                    }
                }
            }
            hits
        }) {
            out.extend(found);
        }
    }
    out
}

impl Render for MediaPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.usages_wanted {
            self.reload_usages(cx);
        }
        if self.lightbox {
            self.keep_rendered(window, cx);
            return self.render_lightbox(window, cx);
        }
        self.consume_frame_intent(cx);
        self.keep_rendered(window, cx);
        self.ensure_review(cx);
        let phone = touch::is_phone(cx);
        let column = !self.comments.is_empty() || (self.drawing && !phone);
        let composer = self.composer.as_ref().map(|(view, at, _)| {
            if phone {
                return dr_view_review::composer::sheet("material-comment", view, window, cx);
            }
            deferred(
                anchored()
                    .position(*at)
                    .snap_to_window_with_margin(px(12.0))
                    .child(view.clone()),
            )
            .into_any_element()
        });
        div()
            .id(ElementId::Name(format!("material-page-{}", self.id).into()))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .size_full()
            .flex()
            .flex_col()
            .child(self.head(window, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .map(|el| {
                        if phone {
                            el.flex_col().pb(px(touch::foot(cx)))
                        } else {
                            el.flex_row()
                        }
                    })
                    .child(self.stage(window, cx))
                    .when(column, |d| d.child(self.column(window, cx))),
            )
            .children(composer)
            .into_any_element()
    }
}
