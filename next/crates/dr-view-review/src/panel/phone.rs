//! The Review tab on a phone (the prototype the author approved on
//! 2026-12-25; `docs/rust-rewrite/phone.md`).
//!
//! It is a list as on the desktop, at a finger's sizes: one row over it (this
//! entry or all of them, what is shown), a card tapped goes to its passage,
//! its words tapped are written in as they stand, a card held opens its
//! actions across the foot. What a pointer needs alone (a card's fold, its
//! resize handle) is not drawn.
//!
//! The button beside a card's ring shows its comment on a page of its own:
//! the passage it sits on, the comment, and what can be done about it. The
//! pages are what the list has, in its order; a finger moves them up and
//! down, past half of one or with a flick to the next. The way back is at the
//! head, and the list is where the page's comment is. How wide the panel
//! stands has no say in which of the two is shown (the author, 2026-12-30).

use dr_ui::components::{MenuItem, menu};
use dr_ui::touch;
use gpui::{
    DispatchPhase, HitboxBehavior, ScrollDelta, ScrollEvent, ScrollHandle, TouchPhase, size,
};

use super::*;
use crate::v3::Passage;

/// What a finger hits: a button, a ring, a group's name.
pub(super) const HIT: f32 = 44.0;
/// A card's ring, as [`ReviewView::check`] draws it for a finger.
const RING: f32 = 22.0;
/// Beside the words of a button under a page, and between them and its icon.
const ACT_PAD: f32 = 10.0;
const ACT_GAP: f32 = 8.0;
/// A page's sides.
const PAGE_PAD: f32 = 22.0;
/// The most of a page the comment takes; past it, it scrolls in its place.
const BODY_SHARE: f32 = 0.4;
/// The same while it is written in and the keyboard has the page's foot.
const WRITTEN_SHARE: f32 = 0.6;
/// How far from its box's ends the line written in stays.
const CARET_CLEAR: f32 = 12.0;
/// How far from the ends of the list's room a card written in stays.
const CARD_CLEAR: f32 = 8.0;
/// A finger faster than this (px a second) turns the page wherever it is.
const FLICK: f32 = 420.0;
/// How much of a pan is followed where there is no page to go to.
const REBOUND: f32 = 0.3;

/// What the phone's drawing keeps of its own.
#[derive(Default)]
pub(super) struct PhoneReview {
    /// One comment a page, not the list.
    pub(super) paged: bool,
    /// The one of the two shown coming in over the ground.
    turned: Option<Tween>,
    /// The comment the pages were left at, for the list to have in sight.
    pub(super) left_at: Option<String>,
    /// The card of filters is open.
    filters: bool,
    pages: Pages,
    /// The passages the pages show, and when each was read.
    passages: HashMap<String, (Instant, Option<Passage>)>,
    asking: HashSet<String>,
    /// The pages' size as last drawn.
    size: Cell<gpui::Size<f32>>,
    /// The comment in sight, scrolled when it is longer than its room.
    body: ScrollHandle,
    /// The caret last brought into that room (its left, its line's top), and
    /// how high the room was then.
    line: Rc<Cell<Option<(i32, i32, i32)>>>,
    /// The list's row a comment is written in, and the comment: kept drawn
    /// while it is out of the window, or the keyboard would go.
    pub(super) held: Option<(usize, String)>,
    /// A comment was being written in as the finger came down on a card.
    wrote: Cell<bool>,
}

impl PhoneReview {
    /// Another book is shown.
    pub(super) fn forget(&mut self) {
        self.filters = false;
        self.paged = false;
        self.turned = None;
        self.left_at = None;
        self.pages = Pages::default();
        self.passages.clear();
        self.asking.clear();
        self.held = None;
    }

    /// The list's rows are other ones, and know nothing of what is written.
    pub(super) fn rows_moved(&mut self) {
        if let Some((row, _)) = &mut self.held {
            *row = usize::MAX;
        }
    }
}

/// A finger's pan over the pages.
#[derive(Clone, Copy, Debug)]
struct PagePan {
    /// Whether it moves the pages: known once it has a direction.
    mine: Option<bool>,
    moved: f32,
    speed: f32,
    last: Instant,
}

/// Which comment is in sight and how far its page is from its place.
struct Pages {
    /// The pages, in order: the list's comments, one just resolved in its old
    /// place until its page has gone.
    order: Vec<String>,
    at: Option<String>,
    /// The comment the pages were opened at.
    opened: Option<String>,
    /// How far below its place the page in sight is, in px.
    slide: Tween,
    pan: Option<PagePan>,
    /// The finger is up and its momentum still arrives: it moves nothing.
    coasting: bool,
    /// A comment resolved from its page, and whether its page is going.
    leaving: Option<(String, bool)>,
}

impl Default for Pages {
    fn default() -> Pages {
        Pages {
            order: Vec::new(),
            at: None,
            opened: None,
            slide: Tween::still(0.0),
            pan: None,
            coasting: false,
            leaving: None,
        }
    }
}

impl Pages {
    fn index(&self) -> Option<usize> {
        let at = self.at.as_deref()?;
        self.order.iter().position(|id| id == at)
    }

    /// The list now has `listed`, in its order: the page in sight stays, or,
    /// gone, gives way to the one in its place.
    fn keep(&mut self, mut listed: Vec<String>) {
        let was = self.index();
        if let Some((id, _)) = &self.leaving
            && let Some(ix) = self.order.iter().position(|o| o == id)
        {
            listed.retain(|o| o != id);
            listed.insert(ix.min(listed.len()), id.clone());
        }
        self.order = listed;
        if self.index().is_none() {
            let ix = was.unwrap_or(0).min(self.order.len().saturating_sub(1));
            self.at = self.order.get(ix).cloned();
        }
    }

    /// The page `by` pages on, if there is one.
    fn beside(&self, by: i32) -> Option<&String> {
        let ix = i32::try_from(self.index()?).ok()? + by;
        self.order.get(usize::try_from(ix).ok()?)
    }

    /// Where the page in sight stands while a finger has moved `moved`.
    fn follow(&self, moved: f32, page: f32) -> f32 {
        let there = self.beside(if moved < 0.0 { 1 } else { -1 }).is_some();
        if there {
            moved.clamp(-page, page)
        } else {
            moved * REBOUND
        }
    }

    /// The page a finger let go of at `moved` px and `speed` px a second
    /// goes to: past half a page or with a flick, the one beside.
    fn turn(moved: f32, speed: f32, page: f32) -> i32 {
        let flick = speed.abs() > FLICK && speed.signum() == moved.signum();
        if flick || moved.abs() > page / 2.0 {
            if moved < 0.0 { 1 } else { -1 }
        } else {
            0
        }
    }

    /// Goes to the page `by` pages on from where the one in sight now
    /// stands, sliding (or, without motion, at once).
    fn go(&mut self, by: i32, page: f32, now: Instant, reduce: bool) {
        let from = self.slide.value(now);
        let from = match self.beside(by).cloned() {
            Some(id) if by != 0 => {
                self.at = Some(id);
                from + page * by as f32
            }
            _ => from,
        };
        self.slide = Tween::still(from);
        self.slide
            .retarget_motion(0.0, now, motion::STRUCTURAL, reduce);
    }
}

/// Done with the comment written in: it is stored as the keyboard goes.
pub(super) fn written(window: &mut Window, cx: &mut gpui::App) {
    window.blur(cx);
    window.dismiss_virtual_keyboard();
}

type Choose = Rc<dyn Fn(&mut ReviewView, &mut Context<ReviewView>)>;
type Run = Rc<dyn Fn(&mut ReviewView, &mut Window, &mut Context<ReviewView>)>;

/// One of the buttons under a page's comment.
struct Act {
    part: &'static str,
    label: SharedString,
    /// `None`: the row has room for the words alone.
    icon: Option<AnyElement>,
    /// Its words beside its icon, sharing the row; or the icon alone.
    wide: bool,
    on: bool,
    disabled: bool,
    run: Run,
}

/// How wide a button's words are.
fn act_word(label: &SharedString, theme: &Theme, window: &Window) -> f32 {
    let run = gpui::TextRun {
        len: label.len(),
        font: Role::Ui.font(gpui::FontWeight::NORMAL),
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let size = px(theme.scale.secondary);
    let line = (window.text_system()).shape_line(label.clone(), size, &[run], None);
    f32::from(line.width()).ceil()
}

impl ReviewView {
    /// Shows comment `id` on a page of its own.
    pub fn open_page(&mut self, id: &str, cx: &mut Context<Self>) {
        self.exit_inline_edit(cx);
        self.phone.pages = Pages {
            at: Some(id.to_owned()),
            opened: Some(id.to_owned()),
            ..Pages::default()
        };
        self.phone.body.set_offset(point(px(0.0), px(0.0)));
        self.phone.paged = true;
        self.turn_over(cx);
    }

    /// From the pages back to the list, which has the last one's comment in
    /// sight.
    pub fn close_page(&mut self, cx: &mut Context<Self>) {
        if !self.phone.paged {
            return;
        }
        self.exit_inline_edit(cx);
        // Not turned, it is as it was left.
        let at = self.phone.pages.at.take();
        self.phone.left_at = at.filter(|at| self.phone.pages.opened.as_ref() != Some(at));
        self.auto_scroll_id = None;
        self.show_list();
        self.turn_over(cx);
    }

    /// The list, at once: something else has to be seen in it.
    pub(super) fn show_list(&mut self) {
        self.phone.paged = false;
        self.phone.pages = Pages::default();
    }

    fn turn_over(&mut self, cx: &mut Context<Self>) {
        self.phone.filters = false;
        self.phone.turned = (!reduce_motion(cx)).then(|| {
            let mut turned = Tween::still(0.0);
            turned.retarget_motion(1.0, anim::now(), motion::PAGE_BLEND, false);
            turned
        });
        cx.notify();
    }

    /// The list or the pages, coming in when they took the other's place.
    pub(super) fn phone_turned(&mut self, content: AnyElement, window: &mut Window) -> AnyElement {
        let now = anim::now();
        let shows = self.phone.turned.as_ref().map(|t| t.value(now));
        if self.phone.turned.as_ref().is_some_and(|t| t.settled(now)) {
            self.phone.turned = None;
        }
        anim::keep_going(self.phone.turned.is_some(), window);
        match shows {
            Some(shows) if shows < 1.0 => div()
                .size_full()
                .opacity(shows)
                .child(content)
                .into_any_element(),
            _ => content,
        }
    }

    /// The comment whose page is in sight, while they are shown.
    pub fn page_in_sight(&self) -> Option<&str> {
        self.phone
            .paged
            .then_some(self.phone.pages.at.as_deref())
            .flatten()
    }

    fn can_jump(&self, id: &str) -> bool {
        self.v3
            .as_ref()
            .and_then(|st| st.snapshot.item(id))
            .is_some_and(|i| matches!(i.place, crate::v3::Place::On(_)) && i.target.is_some())
    }

    /// A card tapped goes to its passage; one that has none is edited.
    fn tap_card(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.can_jump(id) {
            self.jump(id, window, cx);
        } else {
            self.edit(id, window, cx);
        }
    }

    /// The row over the list: this entry or all, what is shown, a new
    /// comment.
    pub(super) fn phone_toolbar(
        &self,
        open_count: usize,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (p, s) = (theme.palette, theme.scale);
        let rail = theme.density.rail();
        let entity = cx.entity();
        let scope = {
            let entity = entity.clone();
            Segmented::new(
                ElementId::Name(format!("{}-scope", self.id).into()),
                [
                    self.i18n.t(keys::review_panel::scopes::CURRENT).to_owned(),
                    self.i18n.t(keys::references_panel::filters::ALL).to_owned(),
                ],
                usize::from(!self.current_only),
            )
            .disabled(self.v3.as_ref().is_none_or(|st| st.scope.is_none()))
            .on_change(move |ix, _, cx| {
                entity.update(cx, |this, cx| this.set_current_only(ix == 0, cx));
            })
        };
        let mut label = format!("{} {open_count}", self.i18n.t(keys::v3_review::STATUS_OPEN));
        if self.origin_filter != OriginFilter::All {
            label = format!("{} · {label}", self.origin_label(self.origin_filter));
        }
        let narrowed =
            self.status_filter == StatusFilter::Open || self.origin_filter != OriginFilter::All;
        let ink = p.ink(if narrowed { 1 } else { 3 }).solid();
        let label: SharedString = label.into();
        let filters = {
            let entity = entity.clone();
            div()
                .id(ElementId::Name(format!("{}-filters", self.id).into()))
                .debug_selector(|| "review-phone-filters".into())
                .role(gpui::Role::Button)
                .aria_label(label.clone())
                .h(px(HIT))
                .min_w_0()
                .px(px(6.0))
                .flex()
                .items_center()
                .gap(px(4.0))
                .font_role(Role::Ui)
                .type_px(s.secondary, s.line_body)
                .text_color(ink)
                .child(div().min_w_0().truncate().child(label))
                .child(sand::icon(Icon::ChevronDown, 12.0, ink))
                .on_click(move |_, _, cx| {
                    entity.update(cx, |this, cx| {
                        this.phone.filters = true;
                        cx.notify();
                    });
                })
        };
        let new = PanelIconButton::new(
            ElementId::Name(format!("{}-new-floating", self.id).into()),
            Icon::Plus,
        )
        .label(self.i18n.t(keys::review_panel::NEW_COMMENT))
        .on_click(move |_, window, cx| {
            entity.update(cx, |this, cx| this.open_floating_composer(window, cx));
        });
        div()
            .flex_none()
            .h(px(rail.head_height))
            .px(px(rail.pad_x))
            .flex()
            .items_center()
            .gap(px(rail.item_gap))
            .child(div().flex_none().child(scope))
            .child(div().flex_1())
            .child(filters)
            .child(div().flex_none().child(new))
            // A tap in it counts while the list still coasts.
            .relative()
            .child(dr_ui::touch::fixed())
            .into_any_element()
    }

    fn origin_label(&self, origin: OriginFilter) -> &str {
        self.i18n.t(match origin {
            OriginFilter::All => keys::references_panel::filters::ALL,
            OriginFilter::Manual => keys::v3_review::ORIGIN_MANUAL,
            OriginFilter::Marker => keys::v3_review::ORIGIN_MARKER,
            OriginFilter::Task => keys::v3_review::ORIGIN_TASK,
            OriginFilter::Agent => keys::v3_review::ORIGIN_AGENT,
            OriginFilter::Reader => keys::v3_review::ORIGIN_READER,
        })
    }

    fn filter_row(
        &self,
        name: String,
        label: String,
        on: bool,
        choose: Choose,
        cx: &mut Context<Self>,
    ) -> MenuItem {
        let entity = cx.entity();
        MenuItem::plain(
            ElementId::Name(format!("{}-filter-{name}", self.id).into()),
            label,
        )
        .checked(on)
        .on_click(move |_, _, cx| {
            entity.update(cx, |this, cx| {
                this.phone.filters = false;
                choose(this, cx);
                cx.notify();
            });
        })
    }

    /// The card of what is shown and in which order. The groups are always
    /// the entries': the row over the list has no room to say otherwise.
    pub(super) fn phone_filters(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.phone.filters {
            return None;
        }
        let p = Theme::of(window, cx).palette;
        let only_open = self.status_filter == StatusFilter::Open;
        let next = if only_open {
            StatusFilter::All
        } else {
            StatusFilter::Open
        };
        let mut list = div()
            .py(px(6.0))
            .flex()
            .flex_col()
            .child(self.filter_row(
                "open".into(),
                self.i18n.t(keys::v3_review::STATUS_OPEN).to_owned(),
                only_open,
                Rc::new(move |this, cx| this.set_status_filter(next, cx)),
                cx,
            ))
            .child(menu::separator(p));
        for origin in OriginFilter::ALL {
            list = list.child(self.filter_row(
                format!("origin-{}", origin.index()),
                self.origin_label(origin).to_owned(),
                self.origin_filter == origin,
                Rc::new(move |this, cx| this.set_origin_filter(origin, cx)),
                cx,
            ));
        }
        list = list.child(menu::separator(p));
        for (sort, label) in [
            (SortOrder::Position, keys::v3_review::SORT_POSITION),
            (SortOrder::Newest, keys::v3_review::SORT_NEWEST),
            (SortOrder::Oldest, keys::v3_review::SORT_OLDEST),
            (SortOrder::Updated, keys::left_sidebar::sort::UPDATED_AT),
        ] {
            list = list.child(self.filter_row(
                format!("sort-{}", sort.as_str()),
                self.i18n.t(label).to_owned(),
                self.sort_order == sort,
                Rc::new(move |this, cx| this.set_sort_order(sort, cx)),
                cx,
            ));
        }
        let entity = cx.entity();
        let close: touch::Close = Rc::new(move |_, cx| {
            entity.update(cx, |this, cx| {
                this.phone.filters = false;
                cx.notify();
            });
        });
        Some(touch::sheet(
            ElementId::Name(format!("{}-filter-card", self.id).into()),
            list,
            close,
            window,
            cx,
        ))
    }

    /// A group's name over its cards: a tap opens the entry.
    pub(super) fn phone_group(
        &self,
        row: &ReviewRow,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let ReviewRow::GroupHeader {
            group_key,
            mark,
            mark_color,
            title,
            jump_target,
            count,
            ..
        } = row
        else {
            return None;
        };
        let (p, s) = (theme.palette, theme.scale);
        let entity = cx.entity();
        let head = div()
            .id(ElementId::Name(
                format!("{}-gjump-{group_key}", self.id).into(),
            ))
            .flex_none()
            .h(px(HIT))
            // Its cards are nearer to it than to one another.
            .mb(px(-8.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .children(mark.map(|kind| {
                let mark = KindMark::new(
                    ElementId::Name(format!("{}-gmark-{group_key}", self.id).into()),
                    kind,
                );
                match *mark_color {
                    Some(c) => mark.color(c),
                    None => mark,
                }
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_role(Role::Structure)
                    .type_px(s.body, s.line_body)
                    .text_color(p.ink(1).solid())
                    .child(title.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .font_role(Role::Index)
                    .tabular_nums()
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.ink(4).solid())
                    .child(count.to_string()),
            )
            .when_some(jump_target.clone(), |el, target| {
                el.role(gpui::Role::Button)
                    .aria_label(title.clone())
                    .on_click(move |_, window, cx| {
                        entity.update(cx, |this, cx| {
                            this.jump_to_group(target.clone(), window, cx)
                        });
                    })
            });
        Some(head.into_any_element())
    }

    /// The row of the comment written in stays drawn wherever the list is
    /// scrolled to, and is brought into sight as writing in it begins.
    pub(super) fn hold_written_row(&mut self, cx: &gpui::App) {
        if !touch::is_phone(cx) {
            return;
        }
        let row = self.editing_id().and_then(|id| {
            let at = |key: &ReviewRowKey| matches!(key, ReviewRowKey::Item(row) if row == id);
            Some((self.list_keys.iter().position(at)?, id.to_owned()))
        });
        if self.phone.held == row {
            return;
        }
        let began = row.as_ref().map(|(_, id)| id);
        if began.is_some() && began != self.phone.held.as_ref().map(|(_, id)| id) {
            self.phone.line.set(None);
        }
        if let (Some((ix, _)), Some(editor)) = (&row, self.sheet_editor()) {
            let top = self.list.logical_scroll_top();
            let focus = gpui::Focusable::focus_handle(editor.read(cx), cx);
            self.list.splice_focusable(*ix..*ix + 1, [Some(focus)]);
            self.list.scroll_to(top);
        }
        self.phone.held = row;
    }

    /// Where a comment is and what it says. In the list its ring and its
    /// passage's first words too; on a page those stand beside it. A tap on
    /// what it says writes in it, there.
    fn phone_words(
        &self,
        item: &CommentInfo,
        in_list: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let id = |part: &str| ElementId::Name(format!("{}-{part}-{}", self.id, item.id).into());
        let v3_item = self.v3.as_ref().and_then(|st| st.snapshot.item(&item.id));
        let missing =
            v3_item.is_some_and(|i| i.target_missing && i.place != crate::v3::Place::Gone);
        let where_label = v3_item.map(|i| self.format_where(i)).unwrap_or_default();
        let done = item.status == "resolved";
        let quote = (in_list && item.origin != "marker")
            .then(|| item.quote.as_deref().map(str::trim))
            .flatten()
            .filter(|q| !q.is_empty())
            .map(|q| {
                let short: String = q.chars().take(60).collect();
                if short.len() < q.len() {
                    format!("{short}…")
                } else {
                    short
                }
            });
        let headless = where_label.is_empty() && self.origin_word(item).is_none();
        let text: SharedString = if item.body.text.trim().is_empty() {
            self.i18n.t(keys::comment_rail::card::EMPTY_COMMENT).into()
        } else {
            item.body.text.clone().into()
        };
        let body_sel = format!("{}-card-body-{}", self.id, item.id);
        let conversation = item.agent_conversation.is_some();
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .when(in_list || !headless, |el| {
                let meta =
                    self.card_head_meta(item, where_label, missing && quote.is_none(), &theme);
                let marks = in_list.then(|| {
                    let selector = format!("{}-card-check-{}", self.id, item.id);
                    let ring = div()
                        .flex_none()
                        .debug_selector(move || selector.clone())
                        .child(self.check(item, done, true, window, cx));
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        // A finger's width from middle to middle.
                        .gap(px(HIT - RING))
                        .child(self.to_page(item, &theme, cx))
                        .child(ring)
                });
                el.child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(meta)
                        .children(marks),
                )
            })
            .when(self.write_errors.contains_key(&item.id), |el| {
                el.child(
                    div()
                        .flex_none()
                        .text_color(p.danger.solid())
                        .child(self.i18n.t(keys::common::SAVE_FAILED).to_owned()),
                )
            })
            .children(quote.map(|q| {
                div()
                    .font_role(Role::Prose)
                    .type_px(s.secondary, s.line_body)
                    .text_color(p.ink(3).solid())
                    .when(missing, |d| d.line_through())
                    .child(dr_ui::text::wrapped(q))
            }))
            .when(missing, |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .font_role(Role::Ui)
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.ink(3).solid())
                        .child(sand::icon(Icon::StatusWarning, 13.0, p.ink(3).solid()))
                        .child(self.i18n.t(keys::v3_review::UNLOCATED).to_owned()),
                )
            })
            .child(if self.editing_id() == Some(item.id.as_str()) {
                self.page_field(item, &theme, cx)
            } else {
                let (view, comment) = (cx.entity(), item.id.clone());
                div()
                    .id(id("body"))
                    .debug_selector(move || body_sel.clone())
                    .w_full()
                    .rounded(px(radius::SM))
                    .bg(p.page.solid())
                    .border(px(surface::HAIRLINE))
                    .border_color(p.hairline())
                    .role(gpui::Role::Label)
                    .aria_label(text.clone())
                    // As it is while it is written in.
                    .px(px(PAPER_PAD_X))
                    .py(px(PAPER_PAD_Y))
                    .when(conversation, |d| d.pr(px(40.0)))
                    .text_color(if done { p.ink(3) } else { p.ink(1) }.solid())
                    .when(item.origin == "task" && done, |d| d.line_through())
                    // A checklist item's words are the text's own.
                    .when(item.origin != "task", |el| {
                        el.on_click(move |e: &ClickEvent, window, cx| {
                            cx.stop_propagation();
                            let at = e.position();
                            view.update(cx, |this, cx| {
                                this.open_sheet_at(&comment, Some(at), window, cx);
                            });
                        })
                    })
                    .child(self.rich_body(item, id("rich-body"), text, &theme, cx))
                    .into_any_element()
            })
    }

    /// Beside the ring: the comment on a page of its own. The room around it
    /// is its own, as the ring's is.
    fn to_page(&self, item: &CommentInfo, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        const ICON: f32 = 18.0;
        let around = (HIT - RING) / 2.0;
        let (view, comment) = (cx.entity(), item.id.clone());
        let selector = format!("{}-card-page-{}", self.id, item.id);
        div()
            .id(ElementId::Name(
                format!("{}-page-open-{}", self.id, item.id).into(),
            ))
            .debug_selector(move || selector.clone())
            .flex_none()
            .m(px(-around))
            .size(px(HIT))
            .flex()
            .items_center()
            .justify_center()
            .role(gpui::Role::Button)
            .aria_label(self.i18n.t(keys::v3_review::ON_ITS_OWN).to_owned())
            .child(sand::icon(
                Icon::Fullscreen,
                ICON,
                theme.palette.ink(4).solid(),
            ))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                view.update(cx, |this, cx| this.open_page(&comment, cx));
            })
            .into_any_element()
    }

    /// A comment's card in the list: a tap on its words writes in it, one
    /// beside them goes to its passage, a held finger opens what can be done
    /// about it. While one is written in, a tap on a card is only done with
    /// it.
    pub(super) fn phone_card(
        &self,
        item: &CommentInfo,
        resolved: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(expand) = self.inline_expand_state(&item.id, anim::now()) {
            return self.expanded_card(item, resolved, expand, window, cx);
        }
        let theme = Theme::of(window, cx);
        let rail = theme.density.rail();
        let lit = self.is_card_lit(&item.id, cx);
        let id = |part: &str| ElementId::Name(format!("{}-{part}-{}", self.id, item.id).into());
        let entity = cx.entity();
        let writing = self.editing_id() == Some(item.id.as_str());
        let words = self.phone_words(item, true, window, cx);
        let pinwheel = (!writing)
            .then(|| self.pinwheel_corner(item, window, cx))
            .flatten();
        let follow = writing.then(|| self.follow_row(cx)).flatten();
        let (press, tap, comment) = (entity.clone(), entity.clone(), item.id.clone());
        let card_box = glass::glass_box(
            id("card"),
            Kind::Surface,
            Mode::default(),
            lit,
            Spec::new(Tone::Clear, radius::MD),
            window,
            cx,
        )
        .relative()
        .w_full()
        .px(px(rail.card_pad_x))
        .py(px(rail.card_pad_y))
        // The press itself takes the keyboard from the text.
        .capture_any_mouse_down(move |_, _, cx| {
            let this = press.read(cx);
            this.phone.wrote.set(this.editing_id().is_some());
        })
        .on_click(move |_, window, cx| {
            tap.update(cx, |this, cx| {
                if this.phone.wrote.take() {
                    written(window, cx);
                } else {
                    this.tap_card(&comment, window, cx);
                }
            });
        })
        .child(words.when(resolved && !writing, |d| d.opacity(0.58)))
        .children(pinwheel)
        .children(follow);
        let card = self.wrap_card(id("wrap"), &item.id, card_box, cx);
        let done = item.status == "resolved";
        let held = self.build_source_card_closure(item, done, item.origin == "task", entity);
        // Held while it is written in, its words are what is held.
        self.with_source_card(id("source"), &item.id, card, held, false, writing, cx)
    }

    /// What the list has, in its order: of each entry its comments, then its
    /// checklists' items, folded away or not.
    fn phone_listed(&self) -> Vec<CommentInfo> {
        let fold_tasks = self.origin_filter != OriginFilter::Task;
        (self.shown_groups().into_iter())
            .flat_map(|group| {
                let (tasks, own): (Vec<_>, Vec<_>) =
                    (group.items.into_iter()).partition(|c| fold_tasks && c.origin == "task");
                own.into_iter().chain(tasks)
            })
            .collect()
    }

    /// The row the list goes to from the pages: that of the comment they
    /// were left at, or its entry's name when that is right over it. `None`
    /// when all of the card is in sight as it is.
    pub(super) fn row_left_at(&mut self, keys: &[ReviewRowKey]) -> Option<usize> {
        let id = self.phone.left_at.take()?;
        let ix = (keys.iter()).position(|k| matches!(k, ReviewRowKey::Item(row) if *row == id))?;
        let room = self.list.viewport_bounds();
        let seen = self.list_keys.get(ix) == keys.get(ix)
            && self
                .list
                .bounds_for_item(ix)
                .is_some_and(|card| card.top() >= room.top() && card.bottom() <= room.bottom());
        let named = ix > 0 && matches!(keys[ix - 1], ReviewRowKey::GroupHeader(_));
        (!seen).then_some(if named { ix - 1 } else { ix })
    }

    /// A checklist's item is folded away in the list: its fold opens for the
    /// one the pages were left at.
    pub(super) fn unfold_left_at(&mut self, groups: &[Group]) {
        let Some(id) = &self.phone.left_at else {
            return;
        };
        let group = groups
            .iter()
            .find(|g| g.items.iter().any(|c| c.id == *id && c.origin == "task"));
        if let Some(group) = group {
            self.expanded_tasks.insert(group.key());
        }
    }

    /// Reads the passage of comment `id`, unless it was read just now.
    fn want_passage(&mut self, id: &str, cx: &mut Context<Self>) {
        let fresh = self
            .phone
            .passages
            .get(id)
            .is_some_and(|(at, _)| at.elapsed() < ORIGINAL_FRESH);
        let Some(lib) = self.lib.clone() else {
            return;
        };
        if fresh || !self.phone.asking.insert(id.to_owned()) {
            return;
        }
        let (book, id) = (self.book.clone(), id.to_owned());
        let (asked, comment) = (book.clone(), id.clone());
        let task = cx.background_executor().spawn(async move {
            crate::v3::passage(&lib, &book, &comment).map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let found = task.await;
            this.update(cx, |this, cx| {
                this.phone.asking.remove(&id);
                if this.book != asked {
                    return;
                }
                let found = found.unwrap_or_else(|e| {
                    log::warn!("review: the passage of {id}: {e}");
                    None
                });
                let changed = this.phone.passages.get(&id).map(|(_, p)| p) != Some(&found);
                this.phone.passages.insert(id, (Instant::now(), found));
                if changed {
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Resolves the comment in sight: its check is drawn, then its page goes
    /// and the next comes.
    fn resolve_page(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.phone.pages.leaving.is_some() || self.writing.contains(id) {
            return;
        }
        self.phone.pages.leaving = Some((id.to_owned(), false));
        self.set_done(id, true, cx);
        cx.notify();
    }

    /// Moves a resolved comment's page on once its check is drawn, and
    /// forgets it once it is gone.
    fn settle_pages(&mut self, page: f32, reduce: bool) {
        let now = anim::now();
        let Some((id, going)) = self.phone.pages.leaving.clone() else {
            return;
        };
        if going {
            if self.phone.pages.slide.settled(now) {
                self.phone.pages.leaving = None;
            }
            return;
        }
        if self.writing.contains(&id) || (!reduce && self.checks.contains_key(&id)) {
            return;
        }
        let resolved = self
            .v3
            .as_ref()
            .and_then(|st| st.snapshot.item(&id))
            .is_none_or(|i| i.comment.status.as_str() == "resolved");
        let pages = &mut self.phone.pages;
        // It was not saved (its card says so) and stays; or the finger has
        // already gone on to another.
        if !resolved || pages.at.as_deref() != Some(id.as_str()) {
            pages.leaving = None;
            return;
        }
        let by = match (pages.beside(1), pages.beside(-1)) {
            (Some(_), _) => 1,
            (None, Some(_)) => -1,
            (None, None) => {
                pages.leaving = None;
                return;
            }
        };
        pages.leaving = Some((id, true));
        pages.go(by, page, now, reduce);
        self.phone.body.set_offset(point(px(0.0), px(0.0)));
    }

    /// A pan that came by the pages, `over` them or not. Whether it is
    /// theirs.
    fn pan_pages(
        &mut self,
        e: &ScrollEvent,
        over: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if matches!(e.delta, ScrollDelta::Lines(_)) {
            return false;
        }
        let d = touch::pan_delta(e);
        let (dx, dy) = (f32::from(d.x), f32::from(d.y));
        let now = anim::now();
        let page = self.phone.size.get().height;
        if e.touch_phase == TouchPhase::Started {
            self.phone.pages.coasting = false;
            // While its comment is written in, a page stays.
            let turns = over && self.editing_id().is_none();
            self.phone.pages.pan = turns.then(|| PagePan {
                mine: None,
                moved: self.phone.pages.slide.value(now),
                speed: 0.0,
                last: now,
            });
        } else if self.phone.pages.coasting {
            return true;
        }
        let Some(mut pan) = self.phone.pages.pan else {
            return false;
        };
        if pan.mine.is_none() && (dx != 0.0 || dy != 0.0) {
            // A comment longer than its room scrolls first; at its end the
            // page moves.
            let body = &self.phone.body;
            let (at, most) = (f32::from(body.offset().y), f32::from(body.max_offset().y));
            let scrolls = body.bounds().contains(&e.position)
                && if dy < 0.0 {
                    at > -most + 1.0
                } else {
                    at < -1.0
                };
            pan.mine = Some(dy.abs() >= dx.abs() && !scrolls);
        }
        let mine = pan.mine == Some(true);
        if mine && dy != 0.0 {
            pan.moved += dy;
            // Over the last few movements, not the last alone.
            let dt = now.saturating_duration_since(pan.last).as_secs_f32();
            pan.speed = pan.speed * 0.4 + (dy / dt.max(0.004)) * 0.6;
            pan.last = now;
        }
        if matches!(e.touch_phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            self.phone.pages.pan = None;
            if mine {
                self.phone.pages.coasting = true;
                touch::stop_coasting(window, cx);
                // A finger that rested before it left flicked nothing.
                let rested = now.saturating_duration_since(pan.last) > Duration::from_millis(80);
                let speed = if rested { 0.0 } else { pan.speed };
                let by = Pages::turn(pan.moved, speed, page);
                self.phone.pages.go(by, page, now, reduce_motion(cx));
                if by != 0 {
                    self.phone.body.set_offset(point(px(0.0), px(0.0)));
                }
                cx.notify();
            }
            return mine;
        }
        self.phone.pages.pan = Some(pan);
        if mine {
            self.phone.pages.slide = Tween::still(self.phone.pages.follow(pan.moved, page));
            cx.notify();
        }
        mine
    }

    /// One comment a page, under the row with the way back.
    pub(super) fn phone_pages(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Vec<String>) {
        let reduce = Theme::of(window, cx).reduce_motion;
        let page = self.phone.size.get().height;
        self.settle_pages(page, reduce);
        let listed = self.phone_listed();
        self.phone
            .pages
            .keep(listed.iter().map(|c| c.id.clone()).collect());
        if self.loaded && self.phone.pages.order.is_empty() {
            // Nothing is left to read one by one; the list says so.
            self.show_list();
            let theme = Theme::of(window, cx);
            return self.build_list_content(&theme, cx);
        }
        let now = anim::now();
        anim::keep_going(
            !self.phone.pages.slide.settled(now) || self.phone.pages.leaving.is_some(),
            window,
        );
        let slide = self.phone.pages.slide.value(now);
        let total = self.phone.pages.order.len();
        let mut pages: Vec<AnyElement> = Vec::new();
        let mut number = None;
        if let Some(at) = self.phone.pages.index() {
            number = Some(SharedString::from(format!("{} / {total}", at + 1)));
            for ix in at.saturating_sub(1)..=(at + 1).min(total - 1) {
                let id = self.phone.pages.order[ix].clone();
                // The ones beside are read ahead, and drawn once they show.
                if self.can_jump(&id) {
                    self.want_passage(&id, cx);
                }
                let y = slide + page * (ix as f32 - at as f32);
                if ix != at && (page <= 0.0 || y.abs() >= page - 0.5) {
                    continue;
                }
                // One just resolved may no longer be in the list; its page
                // goes on showing it until it is gone.
                let item = listed.iter().find(|c| c.id == id).cloned().or_else(|| {
                    let state = self.v3.as_ref()?;
                    state.snapshot.item(&id).map(|i| i.card())
                });
                if let Some(item) = item {
                    pages.push(self.phone_page(&item, ix == at, y, window, cx));
                }
            }
        }
        let (measured, panned) = (cx.weak_entity(), cx.weak_entity());
        let content = div()
            .id(ElementId::Name(format!("{}-pages", self.id).into()))
            .debug_selector(|| "review-pages".into())
            .relative()
            .size_full()
            .overflow_hidden()
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let now = size(f32::from(bounds.size.width), f32::from(bounds.size.height));
                        if let Some(view) = measured.upgrade()
                            && view.read(cx).phone.size.replace(now) != now
                        {
                            cx.defer(move |cx| view.update(cx, |_, cx| cx.notify()));
                        }
                        window.insert_hitbox(bounds, HitboxBehavior::Normal)
                    },
                    move |_, hitbox, window, _| {
                        window.on_mouse_event(move |e: &ScrollEvent, phase, window, cx| {
                            if phase != DispatchPhase::Capture {
                                return;
                            }
                            let over = hitbox.should_handle_scroll(window);
                            let taken = panned
                                .update(cx, |view, cx| view.pan_pages(e, over, window, cx))
                                .unwrap_or(false);
                            if taken {
                                cx.stop_propagation();
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
            .children(pages)
            .into_any_element();
        let content = div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.phone_pages_head(number, window, cx))
            .child(div().flex_1().min_h_0().child(content))
            .into_any_element();
        (content, self.phone.pages.order.clone())
    }

    /// The row over the pages: the way back to the list, and which of them
    /// this is.
    fn phone_pages_head(
        &self,
        number: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s, rail) = (theme.palette, theme.scale, theme.density.rail());
        let (pressed, back) = (cx.entity(), cx.weak_entity());
        div()
            .relative()
            .flex_none()
            .h(px(rail.head_height))
            .px(px(rail.pad_x))
            .flex()
            .items_center()
            .justify_between()
            // While the comment is written in, it is off it.
            .id(ElementId::Name(format!("{}-pages-head", self.id).into()))
            .when(self.editing_id().is_some(), |el| {
                el.on_click(|_, window, cx| written(window, cx))
            })
            .child(
                // Its mark stands on the panel's edge.
                div()
                    .debug_selector(|| "review-pages-back".into())
                    .ml(px(-10.0))
                    .child(
                        PanelIconButton::new(
                            ElementId::Name(format!("{}-pages-back", self.id).into()),
                            Icon::ChevronLeft,
                        )
                        .label(self.i18n.t(keys::shell_ui::BACK_PLAIN))
                        .on_click(move |_, _, cx| {
                            pressed.update(cx, |this, cx| this.close_page(cx));
                        }),
                    ),
            )
            .children(number.map(|number| {
                div()
                    .debug_selector(|| "review-pages-number".into())
                    .font_role(Role::Ui)
                    .tabular_nums()
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.ink(4).solid())
                    .child(number)
            }))
            .child(touch::fixed())
            .child(touch::closes_on_back(move |_, cx| {
                let _ = back.update(cx, |this, cx| this.close_page(cx));
            }))
            .into_any_element()
    }

    /// Comment `item`'s page, `y` below its place.
    fn phone_page(
        &self,
        item: &CommentInfo,
        in_sight: bool,
        y: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let id = |part: &str| ElementId::Name(format!("{}-{part}-{}", self.id, item.id).into());
        let page = self.phone.size.get();
        let source = self.source_of(item);
        let color = self.v3.as_ref().and_then(|st| {
            let crate::v3::Place::On(target) = &st.snapshot.item(&item.id)?.place else {
                return None;
            };
            st.mark_colors.as_ref()?(target)
        });
        let from = div()
            .flex_none()
            .h(px(HIT))
            .flex()
            .items_center()
            .gap(px(8.0))
            .children(source.mark.map(|kind| {
                let mark = KindMark::new(id("page-mark"), kind);
                match color {
                    Some(c) => mark.color(c),
                    None => mark,
                }
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_role(Role::Structure)
                    .type_px(s.body, s.line_body)
                    .text_color(p.ink(1).solid())
                    .child(source.title.clone()),
            );
        let writing = self.editing_id() == Some(item.id.as_str());
        let main = self.phone_page_words(item, &source, in_sight, window, cx);
        // The keyboard leaves a page less: what can be done waits for it.
        let acts = !(writing && touch::keyboard_up(cx));
        div()
            .id(id("page"))
            .debug_selector(move || {
                if in_sight {
                    "review-page".into()
                } else {
                    "review-page-beside".into()
                }
            })
            .absolute()
            .left_0()
            .right_0()
            .top(px(y))
            .map(|el| match page.height > 0.0 {
                true => el.h(px(page.height)),
                false => el.h_full(),
            })
            .px(px(PAGE_PAD))
            .pb(px(8.0))
            .flex()
            .flex_col()
            .when(writing, |el| {
                // Off the comment: it is written.
                el.on_click(|_, window, cx| written(window, cx))
            })
            .child(from)
            .child(main)
            .when(acts, |el| el.child(self.phone_acts(item, window, cx)))
            .into_any_element()
    }

    /// The passage of comment `item`, and the comment under it.
    fn phone_page_words(
        &self,
        item: &CommentInfo,
        source: &Source,
        in_sight: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let rail = theme.density.rail();
        let id = |part: &str| ElementId::Name(format!("{}-{part}-{}", self.id, item.id).into());
        let page = self.phone.size.get();
        let passage = self
            .phone
            .passages
            .get(&item.id)
            .and_then(|(_, found)| found.clone())
            .or_else(|| {
                // A field or a cell, or a passage not read yet: its own words.
                let quote = source.quote.as_ref()?.to_string();
                (!quote.trim().is_empty()).then_some(Passage {
                    quote,
                    ..Passage::default()
                })
            })
            .map(|found| super::passage::passage(id("page-passage"), &found, &theme));
        let writing = self.editing_id() == Some(item.id.as_str());
        let words = self.phone_words(item, false, window, cx);
        let pinwheel = (!writing)
            .then(|| self.pinwheel_corner(item, window, cx))
            .flatten();
        let share = if writing && touch::keyboard_up(cx) {
            WRITTEN_SHARE
        } else {
            BODY_SHARE
        };
        let card_box = glass::glass_box(
            id("page-card"),
            Kind::Surface,
            Mode::default(),
            false,
            Spec::new(Tone::Clear, radius::MD),
            window,
            cx,
        )
        .relative()
        .w_full()
        .max_h(px((page.height * share).max(120.0)))
        .flex()
        .flex_col()
        .child(
            scroll_y(id("page-words"))
                .min_h_0()
                .px(px(rail.card_pad_x))
                .py(px(rail.card_pad_y))
                .when(in_sight, |el| el.track_scroll(&self.phone.body))
                .child(words),
        )
        .children(pinwheel)
        .children(writing.then(|| self.follow_line(cx)).flatten());
        let card = self.wrap_card(id("page-wrap"), &item.id, card_box, cx);
        let held = self.build_source_card_closure(item, false, item.origin == "task", cx.entity());
        // Held while it is written in, its words are what is held.
        let card =
            self.with_source_card(id("page-source"), &item.id, card, held, false, writing, cx);
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .when(passage.is_none(), |el| el.justify_center())
            .when(passage.is_some(), |el| el.gap(px(12.0)))
            .children(passage)
            .child(div().flex_none().w_full().child(card))
            .into_any_element()
    }

    /// Keeps the card being written in inside the list's room over the
    /// keyboard, as it comes up and as the text goes on; of one longer than
    /// the room, the line. A finger that scrolls it on has it, until more is
    /// written.
    fn follow_row(&self, cx: &gpui::App) -> Option<AnyElement> {
        let editor = self.sheet_editor()?.read(cx).prose_editor().clone();
        let ix = self.phone.held.as_ref()?.0;
        let (list, kept) = (self.list.clone(), self.phone.line.clone());
        let follow = canvas(
            |_, _, _| {},
            move |card, _, window, cx| {
                let Some(line) = editor.read(cx).caret_bounds() else {
                    return;
                };
                let room = list.viewport_bounds();
                let now = (
                    f32::from(line.left()).round() as i32,
                    f32::from(line.top() - card.top()).round() as i32,
                    f32::from(room.size.height).round() as i32,
                );
                if kept.replace(Some(now)) == Some(now) {
                    return;
                }
                let Some(row) = list.bounds_for_item(ix) else {
                    // Over the window, the first time it is known where.
                    list.scroll_to_reveal_item(ix);
                    kept.set(None);
                    window.request_animation_frame();
                    return;
                };
                // Under the window it is drawn right after the last in
                // sight, short of its place.
                let short = match row.top() < room.bottom() {
                    true => px(0.0),
                    false => row.top() - card.top(),
                };
                let whole = card.size.height + px(2.0 * CARD_CLEAR) <= room.size.height;
                let (what, clear) = if whole {
                    (card, CARD_CLEAR)
                } else {
                    (line, CARET_CLEAR)
                };
                let under = (what.bottom() + short + px(clear) - room.bottom()).max(px(0.0));
                let over = (room.top() + px(clear) - what.top() - short).max(px(0.0));
                if under != over {
                    list.scroll_by(under - over);
                    window.request_animation_frame();
                }
            },
        );
        Some(follow.absolute().inset_0().size_full().into_any_element())
    }

    /// Keeps the line being written in inside the comment's box, when that
    /// is longer than its room. A finger that scrolls it on has it.
    fn follow_line(&self, cx: &gpui::App) -> Option<AnyElement> {
        let editor = self.sheet_editor()?.read(cx).prose_editor().clone();
        let (body, kept) = (self.phone.body.clone(), self.phone.line.clone());
        let follow = canvas(
            |_, _, _| {},
            move |_, _, window, cx| {
                let Some(line) = editor.read(cx).caret_bounds() else {
                    return;
                };
                let (room, at) = (body.bounds(), body.offset());
                let now = (
                    f32::from(line.left()).round() as i32,
                    f32::from(line.top() - room.top() - at.y).round() as i32,
                    f32::from(room.size.height).round() as i32,
                );
                if kept.replace(Some(now)) == Some(now) {
                    return;
                }
                let clear = px(CARET_CLEAR);
                let under = (line.bottom() + clear - room.bottom()).max(px(0.0));
                let over = (room.top() + clear - line.top()).max(px(0.0));
                let to = (at.y - under + over).clamp(-body.max_offset().y, px(0.0));
                if to != at.y {
                    body.set_offset(point(at.x, to));
                    window.request_animation_frame();
                }
            },
        );
        Some(follow.absolute().size_0().into_any_element())
    }

    /// Under a comment: resolve it or open it again, hand it to the Agent, go
    /// to its place.
    fn phone_acts(
        &self,
        item: &CommentInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        const ICON: f32 = 18.0;
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let ink = p.ink(2).solid();
        let leaving = matches!(&self.phone.pages.leaving, Some((id, _)) if *id == item.id);
        // Resolved, and not as its page goes for it.
        let done = item.status == "resolved" && !leaving;
        let drawn = match self.checks.get(&item.id) {
            Some(t) if leaving => t.value(anim::now()),
            _ => 1.0,
        };
        let stroke = div()
            .flex_none()
            .relative()
            .size(px(ICON))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .h_full()
                    .w(px(ICON * drawn))
                    .overflow_hidden()
                    .child(sand::icon(Icon::Check, ICON, ink)),
            )
            .into_any_element();
        let words = |key: dr_i18n::Key| SharedString::from(self.i18n.t(key).to_owned());
        let linked = item.agent_conversation.is_some();
        let nowhere = !self.can_jump(&item.id);
        let (settled, handed, gone_to) = (item.id.clone(), item.id.clone(), item.id.clone());
        let acts = [
            Act {
                part: "resolve",
                label: words(if done {
                    keys::v3_review::REOPEN
                } else {
                    keys::comment_rail::actions::RESOLVE
                }),
                icon: Some(if done {
                    sand::icon(Icon::ArrowBack, ICON, ink).into_any_element()
                } else {
                    stroke
                }),
                wide: true,
                on: leaving,
                disabled: false,
                run: Rc::new(move |this, _, cx| {
                    if done {
                        this.set_done(&settled, false, cx);
                    } else {
                        this.resolve_page(&settled, cx);
                    }
                }),
            },
            Act {
                part: "agent",
                label: words(if linked {
                    keys::v3_review::OPEN_CONVERSATION
                } else {
                    keys::v3_review::HAND_TO_AGENT
                }),
                icon: Some(sand::icon(Icon::Shikigami, ICON, ink).into_any_element()),
                wide: true,
                on: false,
                disabled: false,
                run: Rc::new(move |this, window, cx| {
                    if linked {
                        this.open_agent_conversation(&handed, window, cx);
                    } else {
                        this.hand_to_agent(&handed, String::new(), cx);
                    }
                }),
            },
            Act {
                part: "original",
                label: words(keys::v3_review::VIEW_ORIGINAL),
                icon: Some(
                    sand::icon(
                        Icon::Locate,
                        ICON,
                        if nowhere { p.ink(5).solid() } else { ink },
                    )
                    .into_any_element(),
                ),
                wide: false,
                on: false,
                disabled: nowhere,
                run: Rc::new(move |this, window, cx| this.jump(&gone_to, window, cx)),
            },
        ];
        let mut row = div()
            .flex_none()
            .mt(px(12.0))
            .flex()
            .items_center()
            .gap(px(8.0));
        // Two long words have the row without their icons.
        let words: f32 = (acts.iter().filter(|act| act.wide))
            .map(|act| ACT_PAD * 2.0 + ACT_GAP + ICON + act_word(&act.label, &theme, window))
            .sum();
        let room = self.phone.size.get().width - 2.0 * PAGE_PAD - HIT - 2.0 * 8.0;
        for mut act in acts {
            if act.wide && words > room {
                act.icon = None;
            }
            row = row.child(self.phone_act(item, act, window, cx));
        }
        row.into_any_element()
    }

    fn phone_act(
        &self,
        item: &CommentInfo,
        act: Act,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let entity = cx.entity();
        let Act {
            part,
            label,
            icon,
            wide,
            on,
            disabled,
            run,
        } = act;
        glass::glass_box(
            ElementId::Name(format!("{}-page-{part}-{}", self.id, item.id).into()),
            Kind::Rest,
            Mode {
                disabled,
                ..Mode::default()
            },
            on,
            Spec::new(Tone::Clear, HIT / 2.0).ground(Ground::Uneven),
            window,
            cx,
        )
        .debug_selector(move || format!("review-page-{part}"))
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .h(px(HIT))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(ACT_GAP))
        .font_role(Role::Ui)
        .type_px(s.secondary, s.line_body)
        .text_color(p.ink(if disabled { 5 } else { 1 }).solid())
        .map(|el| match wide {
            // The longer word has more of the row.
            true => el
                .flex_auto()
                .min_w_0()
                .px(px(if icon.is_some() { ACT_PAD } else { 8.0 }))
                .children(icon)
                .child(div().min_w_0().truncate().child(label)),
            false => el.flex_none().w(px(HIT)).children(icon),
        })
        .when(!disabled, |el| {
            el.on_click(move |_, window, cx| {
                entity.update(cx, |this, cx| run(this, window, cx));
            })
        })
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pages(ids: &[&str], at: &str) -> Pages {
        Pages {
            order: ids.iter().map(|s| s.to_string()).collect(),
            at: Some(at.into()),
            ..Pages::default()
        }
    }

    #[test]
    fn a_page_turns_past_half_or_with_a_flick() {
        assert_eq!(Pages::turn(-250.0, 0.0, 600.0), 0);
        assert_eq!(Pages::turn(-301.0, 0.0, 600.0), 1);
        assert_eq!(Pages::turn(301.0, 0.0, 600.0), -1);
        assert_eq!(Pages::turn(-40.0, -900.0, 600.0), 1);
        // Flicked back the way it came: it stays.
        assert_eq!(Pages::turn(-40.0, 900.0, 600.0), 0);
    }

    #[test]
    fn a_pan_past_the_last_page_is_followed_a_little() {
        let p = pages(&["a", "b"], "b");
        assert!((p.follow(-100.0, 600.0) + 30.0).abs() < 0.01);
        assert_eq!(p.follow(100.0, 600.0), 100.0);
        assert_eq!(p.follow(900.0, 600.0), 600.0);
    }

    #[test]
    fn a_turned_page_slides_on_from_under_the_finger() {
        let mut p = pages(&["a", "b"], "a");
        p.slide = Tween::still(-200.0);
        let now = anim::now();
        p.go(1, 600.0, now, false);
        assert_eq!(p.at.as_deref(), Some("b"));
        assert_eq!((p.slide.from, p.slide.to), (400.0, 0.0));
        p.go(1, 600.0, now, true);
        assert_eq!(p.at.as_deref(), Some("b"), "there is no page after it");
        assert_eq!(p.slide.value(now), 0.0);
    }

    #[test]
    fn the_page_in_sight_stays_as_others_come_and_go() {
        let mut p = pages(&["a", "b", "c"], "b");
        p.keep(vec!["x".into(), "b".into(), "c".into()]);
        assert_eq!(p.at.as_deref(), Some("b"));
        // Gone, the one in its place.
        p.keep(vec!["x".into(), "c".into()]);
        assert_eq!(p.at.as_deref(), Some("c"));
        p.keep(vec!["x".into()]);
        assert_eq!(p.at.as_deref(), Some("x"));
        p.keep(Vec::new());
        assert_eq!(p.at, None);
        // A resolved one keeps its place until its page has gone.
        let mut p = pages(&["a", "b", "c"], "b");
        p.leaving = Some(("b".into(), false));
        p.keep(vec!["a".into(), "c".into()]);
        assert_eq!(p.order, ["a", "b", "c"]);
        assert_eq!(p.at.as_deref(), Some("b"));
    }
}
