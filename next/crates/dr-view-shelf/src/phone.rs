//! All Projects on a phone (docs/rust-rewrite/phone.md): the covers two to a
//! row, the latest weeks of writing under them, my templates, my modules and
//! Recently Deleted as three rows, and over the foot the cover style, a new
//! project and import.
//!
//! What the pointer finds on a book's card is one card at the foot, opened by
//! holding the cover; a question (Recently Deleted, deleting for good) is a
//! card there too. Everything longer is a page of its own
//! ([`touch::Page`]): editing a project, Recently Deleted, my templates, my
//! modules, a new project (`templates.rs`).
//!
//! The state and what each act does are the desktop's ([`Shelf`]); only the
//! drawing is here.

use std::rc::Rc;

use dr_i18n::keys;
use dr_i18n::number::{compact, grouped};
use dr_shell::actions::ToggleNotifications;
use dr_shell::strings::{tf, tp};
use dr_shell::{Settings, t};
use dr_ui::{
    Theme,
    components::{HoverCard, IconButton, overlay, paper, scroll_y},
    fonts::{Role, weight},
    glass::{self, Ground, Kind as GlassKind, Mode, Spec, Tone},
    sand::{self, Icon, Readout},
    style::DrStyled,
    tokens::{Rgb, surface},
    touch,
};
use dr_view_sea::{Sea, SeaGlass, first_run, on_sea};
use dr_view_shelf_art::{
    CoverRequest, ShelfCover, WritingWeeks,
    cover::{COVER_H, COVER_W, style_name},
};
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, ElementId, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, canvas, div,
    linear_color_stop, linear_gradient, prelude::FluentBuilder as _, px, relative,
};

use crate::art;
use crate::data::{ShelfBook, progress};
use crate::format;
use crate::view::{
    DialogState, ExportBook, ImportBook, ImportModule, ImportTemplate, Shelf, library_line,
    trash_body,
};

/// The card at the foot, outside the dialogs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FootCard {
    /// The book held, by its id.
    Book(String),
    /// What can be imported.
    Import,
}

/// The room at the page's sides.
const SIDE: f32 = 16.0;
/// Between the two covers of a row, and between the rows.
const GRID_GAP: (f32, f32) = (18.0, 22.0);
/// What the covers stand in from the slips under them.
const GRID_INSET: f32 = 4.0;
/// A cover's height for its width.
const COVER_RATIO: f32 = 4.0 / 3.0;
/// The room round a cover its line of glass runs in.
const RIM: f32 = 3.0;
/// What stands clear over the rows under the covers.
const ROWS_TOP: f32 = 20.0;
/// The weeks of writing across the page.
const WEEKS: usize = 16;
/// The rounds and the pill over the foot.
const FOOT_BUTTON: f32 = 48.0;
/// What of the page fades out over them.
const FOOT_FADE: f32 = 26.0;
/// The smallest a row of a slip gets.
const ROW: f32 = 54.0;

/// The room under the foot's buttons.
fn foot_pad(cx: &App) -> f32 {
    (touch::edge(cx) - 6.0).max(12.0)
}

/// The room a page's scrolling body leaves for the bar over its foot.
pub(crate) fn foot_room(cx: &App) -> f32 {
    FOOT_FADE + FOOT_BUTTON + foot_pad(cx) + 10.0
}

// The shelf.

pub(crate) fn desk(shelf: &mut Shelf, window: &mut Window, cx: &mut Context<Shelf>) -> AnyElement {
    let theme = Theme::of(window, cx);
    let (p, s) = (theme.palette, theme.scale);
    let preparing = first_run::is_preparing_samples(cx);
    let head = head(shelf, window, cx);
    let restore = dr_shell::sync::status(cx).restore.map(|progress| {
        div()
            .id("shelf-restore")
            .debug_selector(|| "shelf-restore".into())
            .mx(px(GRID_INSET))
            .mb(px(14.0))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .justify_between()
                    .gap_x(px(12.0))
                    .font_role(Role::Ui)
                    .type_px(s.secondary, s.line_body)
                    .child(
                        div()
                            .text_color(p.ink(1).solid())
                            .child(t(cx, keys::settings::hosted::restore::TITLE)),
                    )
                    .child(div().text_color(p.muted().solid()).child(progress.line(cx))),
            )
            .child(Readout::new("shelf-restore-progress", progress.ratio()).color(p.ink(2)))
    });
    let first_read = shelf
        .first_read(window, cx)
        .map(|notice| div().mx(px(GRID_INSET)).child(notice));
    let unreadable = shelf
        .unreadable(window, cx)
        .map(|notice| div().mx(px(GRID_INSET)).child(notice));
    let books = shelf
        .data
        .as_ref()
        .map(|d| d.books.clone())
        .unwrap_or_default();
    let empty = shelf.data.is_some() && books.is_empty();
    let width = column(window);
    let now = format::now_ms();
    let covers: Vec<AnyElement> = books
        .into_iter()
        .enumerate()
        .map(|(i, book)| cover(shelf, book, i == 0, width, now, window, cx))
        .collect();
    let heat = heat(shelf, window, cx);
    let rows = rows(shelf, window, cx);
    let ready = shelf.data.is_some();
    let foot = foot(shelf, preparing, window, cx);
    div()
        .relative()
        .size_full()
        .flex()
        .flex_col()
        .child(head)
        .child(
            scroll_y("shelf-phone")
                .debug_selector(|| "shelf-phone".into())
                .flex_1()
                .min_h_0()
                .px(px(SIDE))
                .pt(px(6.0))
                .pb(px(foot_room(cx)))
                .child(touch::settles("shelf-phone"))
                .children(restore)
                .children(first_read)
                .children(unreadable)
                .when(preparing && empty, |el| {
                    el.child(
                        div()
                            .id("shelf-preparing-samples")
                            .mx(px(GRID_INSET))
                            .py(px(24.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .font_role(Role::Ui)
                            .type_px(s.secondary, s.line_body)
                            .text_color(p.muted().solid())
                            .child(sand::icon(Icon::Rotate, 15.0, p.accent.solid()))
                            .child(t(cx, keys::shell_ui::PREPARING_SAMPLES)),
                    )
                })
                .when(!covers.is_empty(), |el| {
                    el.child(
                        div()
                            .px(px(GRID_INSET - RIM))
                            .pt(px(6.0 - RIM))
                            .pb(px(8.0))
                            .grid()
                            .grid_cols(2)
                            .gap_x(px(GRID_GAP.0 - 2.0 * RIM))
                            .gap_y(px(GRID_GAP.1 - RIM))
                            .children(covers),
                    )
                })
                .children(heat)
                .when(ready, |el| {
                    el.child(div().mt(px(ROWS_TOP)).mx(px(GRID_INSET)).child(rows))
                }),
        )
        .child(foot)
        .into_any_element()
}

/// The width of a cover.
fn column(window: &Window) -> f32 {
    let room = f32::from(window.viewport_size().width) - 2.0 * (SIDE + GRID_INSET);
    ((room - GRID_GAP.0) / 2.0).floor()
}

/// The page's name and what the library holds, the bell and the account.
fn head(shelf: &mut Shelf, window: &mut Window, cx: &mut Context<Shelf>) -> AnyElement {
    let theme = Theme::of(window, cx);
    let (p, s) = (theme.palette, theme.scale);
    let line = library_line(shelf.data.as_deref(), cx);
    let ws = shelf.workspace().upgrade();
    let notifications = ws.is_some_and(|ws| ws.read(cx).notifications_open);
    let bell = div()
        .relative()
        .child(overlay::probe(shelf.bell()))
        .child(
            IconButton::new("shelf-notifications", Icon::Furin)
                .label(t(cx, keys::notifications::TITLE))
                .selected(notifications)
                .on_click(|_, window, cx| {
                    window.dispatch_action(Box::new(ToggleNotifications), cx)
                }),
        )
        .when(
            dr_shell::notifications::Notifications::has_pinned(cx),
            |el| el.child(dr_shell::sync::bell_danger_seal(*p)),
        );
    let entity = cx.entity();
    let avatar = dr_shell::account::avatar(26.0, window, cx);
    let account = glass::glass_box(
        "shelf-account",
        GlassKind::Hidden,
        Mode::default(),
        shelf.menu_open(),
        Spec::new(Tone::Clear, s.control_height / 2.0),
        window,
        cx,
    )
    .debug_selector(|| "shelf-account".into())
    .flex_none()
    .size(px(s.control_height))
    .rounded_full()
    .flex()
    .items_center()
    .justify_center()
    .role(gpui::Role::Button)
    .aria_label(dr_shell::account::menu_aria_label(cx))
    .on_click(move |_, window, cx| entity.update(cx, |shelf, cx| shelf.toggle_menu(window, cx)))
    .child(overlay::probe(shelf.account_cell()))
    .child(avatar);
    div()
        .relative()
        .flex_none()
        .pt(px(touch::head(cx) + 6.0))
        .pr(px(12.0))
        .pb(px(8.0))
        .pl(px(SIDE + GRID_INSET))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .font_role(Role::Structure)
                        .type_px(s.title + 6.0, s.line_title + 6.0)
                        .text_color(p.ink(1).solid())
                        .child(t(cx, keys::all_projects::TITLE)),
                )
                .child(
                    div()
                        .debug_selector(|| "shelf-total".into())
                        .truncate()
                        .font_role(Role::Index)
                        .tabular_nums()
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.muted().solid())
                        .child(line),
                ),
        )
        .child(bell)
        .child(account)
        .child(touch::fixed())
        .into_any_element()
}

/// The book's name as the shelf says it.
fn name_of(name: &str, cx: &App) -> SharedString {
    if name.trim().is_empty() {
        t(cx, keys::project_picker::desk::UNTITLED)
    } else {
        name.to_owned().into()
    }
}

/// What a project holds: its book's words, or without one its entries.
fn amount(book: &ShelfBook, cx: &App) -> String {
    let locale = Settings::locale(cx);
    if !book.has_book {
        return tp(
            cx,
            keys::k4_book::ENTRY_COUNT,
            book.entry_count as u64,
            &[("count", &grouped(book.entry_count as u64, locale))],
        )
        .to_string();
    }
    match book.words {
        Some(words) => words_of(words, cx),
        None => t(cx, keys::workspace_word_tally::COUNTING).to_string(),
    }
}

fn words_of(words: u64, cx: &App) -> String {
    format!(
        "{} {}",
        grouped(words, Settings::locale(cx)),
        t(cx, keys::project_picker::desk::WORDS_UNIT)
    )
}

/// A cover's picture `w` × `h`, as much of it as fits at its own proportions;
/// the slip of paper it stands on until it is drawn.
fn picture(
    id: String,
    book: &str,
    request: Option<Rc<CoverRequest>>,
    (w, h): (f32, f32),
    window: &Window,
    cx: &App,
) -> Div {
    let p = Theme::of(window, cx).palette;
    let whole = w * COVER_H / COVER_W;
    div()
        .relative()
        .flex_none()
        .w(px(w))
        .h(px(h))
        .rounded(px(surface::PAGE_RADIUS))
        .overflow_hidden()
        .bg(p.page.solid())
        .children(request.map(|request| {
            div().absolute().left_0().top(px((h - whole) / 2.0)).child(
                ShelfCover::new(
                    ElementId::Name(id.into()),
                    book.to_owned(),
                    art::cover_style(cx),
                    request,
                )
                .size(w, whole),
            )
        }))
}

/// One book: its cover, its name, and what it holds and when it was last
/// written. A tap opens it; a finger held on it opens its card.
fn cover(
    shelf: &Shelf,
    book: ShelfBook,
    latest: bool,
    width: f32,
    now: i64,
    window: &mut Window,
    cx: &mut Context<Shelf>,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let (p, s) = (theme.palette, theme.scale);
    let name = name_of(&book.name, cx);
    let entity = cx.entity();
    let open = {
        let (entity, id) = (entity.clone(), book.id.clone());
        move |e: &ClickEvent, window: &mut Window, cx: &mut App| {
            // Opening a book sends its ring through the sea (M24).
            Sea::of(window, cx).press(e.position(), 1.3, window);
            entity.update(cx, |shelf, cx| shelf.open(&id, window, cx));
        }
    };
    let hold = {
        let id = book.id.clone();
        touch::on_hold(move |_, _, cx| {
            entity.update(cx, |shelf, cx| {
                shelf.show_card(FootCard::Book(id.clone()), cx);
            })
        })
    };
    let request = shelf
        .art
        .as_ref()
        .and_then(|a| a.books.get(&book.id))
        .map(|drawn| drawn.cover.clone());
    let paper = picture(
        format!("shelf-cover-{}", book.id),
        &book.id,
        request,
        (width, (width * COVER_RATIO).round()),
        window,
        cx,
    );
    let sample = first_run::sample_on_shelf(&book.id, cx);
    let radius = surface::PAGE_RADIUS + RIM;
    // The last project written has the line of glass round it at rest, and a
    // sample this launch wrote one that flows until it is opened.
    let paper: AnyElement = if Sea::of(window, cx).is_on() {
        let glass = if latest || sample.waiting {
            SeaGlass::resting(radius)
        } else {
            SeaGlass::bare(radius)
        };
        on_sea(
            ElementId::Name(format!("shelf-card-sea-{}", book.id).into()),
            glass
                .arrive(first_run::arriving(cx))
                .waiting(sample.waiting),
            div().p(px(RIM)).child(paper),
        )
        .into_any_element()
    } else {
        glass::glass_box(
            ElementId::Name(format!("shelf-card-glass-{}", book.id).into()),
            if latest || sample.waiting {
                GlassKind::Rest
            } else {
                GlassKind::Hidden
            },
            Mode {
                waiting: sample.waiting,
                ..Mode::default()
            },
            false,
            Spec::new(Tone::Clear, radius),
            window,
            cx,
        )
        .p(px(RIM))
        .child(paper)
        .into_any_element()
    };
    let (amount, when) = match book.edited_ms {
        Some(at) => (
            format!("{} · ", amount(&book, cx)),
            Some(format::ago(at, now, cx)),
        ),
        None => (amount(&book, cx), None),
    };
    let place = format!("shelf-card-{}", book.id);
    div()
        .id(ElementId::Name(place.clone().into()))
        .debug_selector(move || place)
        .relative()
        .min_w_0()
        .flex()
        .flex_col()
        .role(gpui::Role::Button)
        .aria_label(tf(cx, keys::project_picker::desk::OPEN, &[("name", &name)]))
        .on_click(open)
        .child(paper)
        .child(
            div()
                .mx(px(RIM))
                .mt(px(5.0))
                .truncate()
                .font_role(Role::Structure)
                .weight(weight::MEDIUM)
                .type_px(s.body, s.line_body)
                .text_color(p.ink(1).solid())
                .child(name),
        )
        .child(
            div()
                .mx(px(RIM))
                // Where both do not fit on a line, the time goes under.
                .flex()
                .flex_row()
                .flex_wrap()
                .whitespace_nowrap()
                .font_role(Role::Index)
                .tabular_nums()
                .type_px(s.caption, s.line_caption)
                .text_color(p.muted().solid())
                .child(amount)
                .children(when),
        )
        // A sample written this launch lands on its own ring once it is
        // first drawn (M24).
        .when(sample.landing, |el| {
            el.child(
                canvas(
                    |_, _, _| {},
                    |bounds, _, window, cx| first_run::land_sample(bounds.center(), window, cx),
                )
                .absolute()
                .inset_0(),
            )
        })
        .child(hold)
        .into_any_element()
}

/// The latest weeks of every book together and the year's readings, on a
/// slip; nothing before the first words, or while no project has 成书.
fn heat(shelf: &Shelf, window: &mut Window, cx: &mut Context<Shelf>) -> Option<AnyElement> {
    let (art, data) = (shelf.art.as_ref()?, shelf.data.as_ref()?);
    let written = art.year.total.iter().any(|words| *words > 0);
    if !written || !data.books.iter().any(|b| b.has_book) {
        return None;
    }
    let p = Theme::of(window, cx).palette;
    let width = f32::from(window.viewport_size().width) - 2.0 * (SIDE + GRID_INSET + 14.0);
    Some(
        // A slip is as wide as what it stands in: the sides are outside it.
        div()
            .mt(px(24.0))
            .mx(px(GRID_INSET))
            .child(glass::surface(
                Ground::flat(p.paper),
                paper::slip_box("shelf-heat", p)
                    .debug_selector(|| "shelf-heat".into())
                    .px(px(14.0 - surface::HAIRLINE))
                    .pt(px(14.0))
                    .pb(px(12.0))
                    .role(gpui::Role::Group)
                    .aria_label(t(cx, keys::project_picker::heat::LABEL))
                    .child(WritingWeeks::new(
                        "shelf-heat-weeks",
                        art.year.clone(),
                        WEEKS,
                        width,
                    )),
            ))
            .into_any_element(),
    )
}

/// My templates, my modules and Recently Deleted.
fn rows(shelf: &Shelf, window: &mut Window, cx: &mut Context<Shelf>) -> AnyElement {
    let locale = Settings::locale(cx);
    let (templates, modules, trashed) = shelf.data.as_ref().map_or((0, 0, 0), |d| {
        (d.templates.len(), d.modules.len(), d.trashed.len())
    });
    let own = dr_shell::v3::custom_templates_enabled(cx);
    let count = |n: usize| (n > 0).then(|| SharedString::from(grouped(n as u64, locale)));
    let entity = cx.entity();
    let go = |to: fn(&mut Shelf, &mut Window, &mut Context<Shelf>)| {
        let entity = entity.clone();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            entity.update(cx, |shelf, cx| to(shelf, window, cx))
        }
    };
    let mut list = Vec::new();
    if own && templates > 0 {
        list.push(
            row(
                "shelf-my-templates".into(),
                Icon::Layers,
                t(cx, keys::project_templates::MY_TEMPLATES),
                count(templates),
                Icon::ChevronRight,
                window,
                cx,
            )
            .on_click(go(Shelf::open_templates))
            .into_any_element(),
        );
    }
    if own && modules > 0 {
        list.push(
            row(
                "shelf-my-modules".into(),
                Icon::Stitched,
                t(cx, keys::module_bench::MY_MODULES),
                count(modules),
                Icon::ChevronRight,
                window,
                cx,
            )
            .on_click(go(Shelf::open_modules))
            .into_any_element(),
        );
    }
    list.push(
        row(
            "shelf-deleted".into(),
            Icon::Trash,
            t(cx, keys::project_picker::desk::TRASH_ENTRY),
            count(trashed),
            Icon::ChevronRight,
            window,
            cx,
        )
        .on_click(go(Shelf::open_deleted))
        .into_any_element(),
    );
    slip("shelf-rows", list, window, cx)
}

/// Rows on one slip of paper, a hairline between them.
fn slip(id: &'static str, rows: Vec<AnyElement>, window: &Window, cx: &App) -> AnyElement {
    let p = Theme::of(window, cx).palette;
    glass::surface(
        Ground::flat(p.paper),
        paper::slip_box(id, p)
            .debug_selector(move || id.into())
            .gap(px(0.0))
            .children(rows.into_iter().enumerate().map(|(i, row)| {
                div()
                    .when(i > 0, |el| {
                        el.child(
                            div()
                                .mx(px(SIDE))
                                .h(px(surface::HAIRLINE))
                                .bg(p.ink(1).alpha(0.08)),
                        )
                    })
                    .child(row)
            })),
    )
    .into_any_element()
}

/// One row of a slip: its mark, its words, what it holds, and what a tap
/// does (`end`).
fn row(
    id: String,
    icon: Icon,
    label: SharedString,
    value: Option<SharedString>,
    end: Icon,
    window: &mut Window,
    cx: &mut App,
) -> gpui::Stateful<Div> {
    let theme = Theme::of(window, cx);
    let (p, s) = (theme.palette, theme.scale);
    let selector = id.clone();
    glass::glass_box(
        ElementId::Name(id.into()),
        GlassKind::Hidden,
        Mode::default(),
        false,
        Spec::new(Tone::Clear, surface::PAGE_RADIUS),
        window,
        cx,
    )
    .debug_selector(move || selector)
    .w_full()
    .min_h(px(ROW))
    .px(px(SIDE))
    .py(px(9.0))
    .flex()
    .flex_row()
    .items_center()
    .gap(px(12.0))
    .role(gpui::Role::Button)
    .aria_label(label.clone())
    .child(sand::icon(icon, 20.0, p.ink(3).solid()))
    .child(
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .font_role(Role::Ui)
            .type_px(s.body, s.line_body)
            .text_color(p.ink(1).solid())
            .child(label),
    )
    .children(value.map(|value| {
        div()
            .flex_none()
            .font_role(Role::Ui)
            .tabular_nums()
            .type_px(s.secondary, s.line_body)
            .text_color(p.ink(3).solid())
            .child(value)
    }))
    .child(sand::icon(end, 16.0, p.muted().solid()))
}

/// The bar over the foot: the cover style, a new project, import.
fn foot(
    shelf: &Shelf,
    preparing: bool,
    window: &mut Window,
    cx: &mut Context<Shelf>,
) -> AnyElement {
    let entity = cx.entity();
    let style = art::cover_style(cx);
    let turn = {
        let entity = entity.clone();
        round(
            "shelf-cover-turn",
            Icon::Rotate,
            tf(
                cx,
                keys::project_picker::desk::cover_style::TURN,
                &[("name", &style_name(style, cx))],
            ),
            false,
            window,
            cx,
        )
        .on_click(move |_, _, cx| {
            entity.update(cx, |shelf, cx| shelf.turn_covers(style.next(), cx))
        })
    };
    let new = {
        let entity = entity.clone();
        pill(
            "shelf-new",
            Some(Icon::Plus),
            t(cx, keys::all_projects::NEW_PROJECT),
            Pill {
                off: preparing,
                ..Pill::default()
            },
            window,
            cx,
        )
        .when(!preparing, |el| {
            el.on_click(move |_, window, cx| {
                entity.update(cx, |shelf, cx| shelf.start_create(window, cx))
            })
        })
    };
    let import = round(
        "shelf-import",
        Icon::ArrowIn,
        t(cx, keys::user_menu::IMPORT),
        shelf.card == Some(FootCard::Import),
        window,
        cx,
    )
    .on_click(move |_, _, cx| entity.update(cx, |shelf, cx| shelf.show_card(FootCard::Import, cx)));
    foot_bar(
        vec![
            turn.into_any_element(),
            new.into_any_element(),
            import.into_any_element(),
        ],
        window,
        cx,
    )
}

/// Buttons over a page's foot; what scrolls under them fades into the desk.
pub(crate) fn foot_bar(buttons: Vec<AnyElement>, window: &Window, cx: &App) -> AnyElement {
    let p = Theme::of(window, cx).palette;
    let under = FOOT_BUTTON + foot_pad(cx);
    glass::surface(
        Ground::Uneven,
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .h(px(FOOT_FADE + under))
            .child(div().absolute().inset_0().bg(linear_gradient(
                180.0,
                linear_color_stop(p.desk.alpha(0.0), 0.0),
                linear_color_stop(p.desk.solid(), FOOT_FADE / (FOOT_FADE + under)),
            )))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(under))
                    .px(px(SIDE))
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(px(10.0))
                    .occlude()
                    .children(buttons)
                    .child(touch::fixed()),
            ),
    )
    .into_any_element()
}

/// A round button over the foot.
fn round(
    id: &'static str,
    icon: Icon,
    label: SharedString,
    on: bool,
    window: &mut Window,
    cx: &mut App,
) -> gpui::Stateful<Div> {
    let p = Theme::of(window, cx).palette;
    glass::glass_box(
        id,
        GlassKind::Rest,
        Mode::default(),
        on,
        Spec::new(Tone::Clear, FOOT_BUTTON / 2.0),
        window,
        cx,
    )
    .debug_selector(move || id.into())
    .flex_none()
    .size(px(FOOT_BUTTON))
    .rounded_full()
    .flex()
    .items_center()
    .justify_center()
    .role(gpui::Role::Button)
    .aria_label(label)
    .child(sand::icon(icon, 22.0, p.ink(2).solid()))
}

/// How a pill is drawn.
#[derive(Clone, Copy)]
pub(crate) struct Pill {
    pub height: f32,
    /// The one the card or the page is for: its line of glass is lit.
    pub main: bool,
    pub ink: Option<Rgb>,
    /// It does not answer.
    pub off: bool,
    /// One of two that share a row while both can say all of their words;
    /// else each has a row.
    pub shares: bool,
}

impl Default for Pill {
    fn default() -> Pill {
        Pill {
            height: FOOT_BUTTON,
            main: false,
            ink: None,
            off: false,
            shares: false,
        }
    }
}

/// A long round button that takes the width it is given.
pub(crate) fn pill(
    id: impl Into<SharedString>,
    icon: Option<Icon>,
    label: SharedString,
    look: Pill,
    window: &mut Window,
    cx: &mut App,
) -> gpui::Stateful<Div> {
    let theme = Theme::of(window, cx);
    let (p, s) = (theme.palette, theme.scale);
    let id: SharedString = id.into();
    let selector = id.to_string();
    let ink = match look.off {
        true => p.ink(4),
        false => look.ink.unwrap_or(p.ink(1)),
    }
    .solid();
    glass::glass_box(
        ElementId::Name(id),
        GlassKind::Rest,
        Mode {
            disabled: look.off,
            ..Mode::default()
        },
        look.main,
        Spec::new(Tone::Clear, look.height / 2.0),
        window,
        cx,
    )
    .debug_selector(move || selector)
    .map(|el| match look.shares {
        true => el.flex_grow(1.0).flex_basis(relative(0.46)),
        false => el.flex_1().min_w_0(),
    })
    .h(px(look.height))
    .px(px(12.0))
    .rounded_full()
    .flex()
    .flex_row()
    .items_center()
    .justify_center()
    .gap(px(7.0))
    .role(gpui::Role::Button)
    .aria_label(label.clone())
    .font_role(Role::Ui)
    .when(look.main, |el| el.weight(weight::MEDIUM))
    .type_px(s.body, s.line_body)
    .text_color(ink)
    .children(icon.map(|icon| sand::icon(icon, 18.0, ink)))
    .child(
        div()
            .map(|el| match look.shares {
                true => el.flex_none().whitespace_nowrap(),
                false => el.min_w_0().truncate(),
            })
            .child(label),
    )
}

// The cards at the foot.

/// The open card: the book held, or what can be imported.
pub(crate) fn foot_card(
    shelf: &Shelf,
    window: &mut Window,
    cx: &mut Context<Shelf>,
) -> Option<AnyElement> {
    let (id, content) = match shelf.card.as_ref()? {
        FootCard::Book(id) => {
            let book = shelf.data.as_ref()?.books.iter().find(|b| b.id == *id)?;
            ("shelf-held", book_card(shelf, book.clone(), window, cx))
        }
        FootCard::Import => ("shelf-import-card", import_card(window, cx)),
    };
    let entity = cx.entity();
    let close: touch::Close = Rc::new(move |_, cx| {
        entity.update(cx, |shelf, cx| {
            shelf.card = None;
            cx.notify();
        })
    });
    Some(touch::sheet(id, content, close, window, cx))
}

/// A held book: its name and when it was written, its summary, its last
/// thirty days, how far it is, and what can be done with it.
fn book_card(
    shelf: &Shelf,
    book: ShelfBook,
    window: &mut Window,
    cx: &mut Context<Shelf>,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let (p, s) = (theme.palette, theme.scale);
    let locale = Settings::locale(cx);
    let entity = cx.entity();
    let when = book
        .edited_ms
        .map(|at| format::ago(at, format::now_ms(), cx));
    let recent = shelf
        .art
        .as_ref()
        .filter(|_| book.has_book)
        .map(|art| art.recent(&book.id).iter().sum::<u64>());
    let far = book
        .words
        .filter(|_| book.has_book)
        .and_then(|words| progress(words, book.word_target))
        .zip(book.word_target);
    let kv = |id: &'static str, key: SharedString, value: SharedString| {
        div()
            .debug_selector(move || id.into())
            .py(px(6.0))
            .flex()
            .flex_row()
            .items_baseline()
            .gap(px(14.0))
            .child(
                div()
                    .flex_none()
                    .min_w(px(58.0))
                    .font_role(Role::Ui)
                    .type_px(s.caption, s.line_body)
                    .text_color(p.muted().solid())
                    .child(key),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_role(Role::Ui)
                    .tabular_nums()
                    .type_px(s.body, s.line_body)
                    .text_color(p.ink(1).solid())
                    .child(value),
            )
    };
    let act = |id: &'static str,
               icon: Icon,
               label: SharedString,
               run: fn(&mut Shelf, ShelfBook, &mut Window, &mut Context<Shelf>),
               window: &mut Window,
               cx: &mut App| {
        let (entity, book) = (entity.clone(), book.clone());
        glass::glass_box(
            id,
            GlassKind::Hidden,
            Mode::default(),
            false,
            Spec::new(Tone::Clear, 23.0),
            window,
            cx,
        )
        .debug_selector(move || id.into())
        .flex_grow(1.0)
        .h(px(46.0))
        .px(px(8.0))
        .rounded_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(7.0))
        .whitespace_nowrap()
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .font_role(Role::Ui)
        .type_px(s.secondary, s.line_body)
        .text_color(p.ink(2).solid())
        .on_click(move |_, window, cx| {
            entity.update(cx, |shelf, cx| {
                shelf.card = None;
                run(shelf, book.clone(), window, cx);
                cx.notify();
            })
        })
        .child(sand::icon(icon, 18.0, p.ink(2).solid()))
        .child(label)
    };
    let acts = div()
        .px(px(10.0))
        .pb(px(4.0))
        .flex()
        .flex_row()
        .flex_wrap()
        .child(act(
            "shelf-held-edit",
            Icon::Edit,
            t(cx, keys::common::EDIT),
            |shelf, book, window, cx| shelf.start_edit(book, window, cx),
            window,
            cx,
        ))
        .child(act(
            "shelf-held-export",
            Icon::ArrowOut,
            t(cx, keys::skills::EXPORT),
            |_, book, window, cx| {
                window.dispatch_action(Box::new(ExportBook { book: book.id }), cx)
            },
            window,
            cx,
        ))
        .child(act(
            "shelf-held-trash",
            Icon::Trash,
            t(cx, keys::project_picker::desk::MOVE_TO_TRASH),
            |shelf, book, window, cx| shelf.ask_trash(book, window, cx),
            window,
            cx,
        ));
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .px(px(18.0))
                .pt(px(14.0))
                .pb(px(6.0))
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(9.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_role(Role::Structure)
                                .weight(weight::MEDIUM)
                                .type_px(s.title, s.line_title)
                                .text_color(p.ink(1).solid())
                                .child(name_of(&book.name, cx)),
                        )
                        .children(when.map(|when| {
                            div()
                                .flex_none()
                                .font_role(Role::Ui)
                                .type_px(s.caption, s.line_caption)
                                .text_color(p.muted().solid())
                                .child(when)
                        })),
                )
                .when(!book.summary.trim().is_empty(), |el| {
                    el.child(
                        div()
                            .debug_selector(|| "shelf-held-summary".into())
                            .mt(px(6.0))
                            .mb(px(4.0))
                            .font_role(Role::Structure)
                            .type_px(s.body, s.line_body + 2.0)
                            .text_color(p.ink(2).solid())
                            .child(dr_ui::text::wrapped(book.summary.clone())),
                    )
                })
                .children(recent.map(|words| {
                    kv(
                        "shelf-held-recent",
                        t(cx, keys::project_picker::desk::RECENT),
                        words_of(words, cx).into(),
                    )
                }))
                .children(far.map(|(done, target)| {
                    div()
                        .child(kv(
                            "shelf-held-progress",
                            t(cx, keys::project_picker::desk::PROGRESS),
                            tf(
                                cx,
                                keys::project_picker::desk::GOAL,
                                &[
                                    ("pct", &((done * 100.0).round() as u32)),
                                    ("target", &compact(target.max(0) as u64, locale)),
                                ],
                            ),
                        ))
                        .child(
                            div()
                                .mt(px(2.0))
                                .mb(px(8.0))
                                .child(Readout::new("shelf-held-bar", done).color(p.ink(2))),
                        )
                })),
        )
        .child(
            div()
                .mx(px(16.0))
                .my(px(2.0))
                .h(px(surface::HAIRLINE))
                .bg(p.hairline()),
        )
        .child(acts)
        .into_any_element()
}

/// The files that can be brought in.
fn import_card(window: &mut Window, cx: &mut Context<Shelf>) -> AnyElement {
    let theme = Theme::of(window, cx);
    let (p, s) = (theme.palette, theme.scale);
    let entity = cx.entity();
    let line = |id: &'static str,
                icon: Icon,
                label: SharedString,
                run: fn(&mut Window, &mut App),
                window: &mut Window,
                cx: &mut App| {
        let entity = entity.clone();
        glass::glass_box(
            id,
            GlassKind::Hidden,
            Mode::default(),
            false,
            Spec::new(Tone::Clear, 12.0),
            window,
            cx,
        )
        .debug_selector(move || id.into())
        .min_h(px(46.0))
        .px(px(10.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .font_role(Role::Ui)
        .type_px(s.body, s.line_body)
        .text_color(p.ink(1).solid())
        .on_click(move |_, window, cx| {
            entity.update(cx, |shelf, cx| {
                shelf.card = None;
                cx.notify();
            });
            run(window, cx);
        })
        .child(sand::icon(icon, 20.0, p.ink(3).solid()))
        .child(div().flex_1().min_w_0().child(label))
    };
    let own = dr_shell::v3::custom_templates_enabled(cx);
    let mut rows = vec![line(
        "shelf-import-book",
        Icon::ArrowIn,
        t(cx, keys::all_projects::IMPORT_FILE),
        |window, cx| window.dispatch_action(Box::new(ImportBook), cx),
        window,
        cx,
    )];
    if own {
        rows.push(line(
            "shelf-import-template",
            Icon::Layers,
            t(cx, keys::all_projects::IMPORT_TEMPLATE_FILE),
            |window, cx| window.dispatch_action(Box::new(ImportTemplate), cx),
            window,
            cx,
        ));
        rows.push(line(
            "shelf-import-module",
            Icon::Stitched,
            t(cx, keys::module_bench::IMPORT_MODULE_FILE),
            |window, cx| window.dispatch_action(Box::new(ImportModule), cx),
            window,
            cx,
        ));
    }
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .px(px(20.0))
                .pt(px(14.0))
                .pb(px(4.0))
                .font_role(Role::Structure)
                .type_px(s.secondary, s.line_body)
                .text_color(p.ink(3).solid())
                .child(t(cx, keys::user_menu::IMPORT)),
        )
        .child(div().px(px(8.0)).pb(px(8.0)).children(rows))
        .into_any_element()
}

/// A question at the foot.
struct Ask {
    id: &'static str,
    title: SharedString,
    body: Vec<SharedString>,
    yes: SharedString,
    danger: bool,
}

/// `ask` as a card at the foot: `no` closes it, `yes` does it. Neither
/// answers while it is being done.
fn question(
    shelf: &Shelf,
    ask: Ask,
    yes: fn(&mut Shelf, &mut Window, &mut Context<Shelf>),
    window: &mut Window,
    cx: &mut Context<Shelf>,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let (p, s) = (theme.palette, theme.scale);
    let busy = shelf.is_busy();
    let entity = cx.entity();
    let look = Pill {
        height: 44.0,
        off: busy,
        shares: true,
        ..Pill::default()
    };
    let back: touch::Close = {
        let entity = entity.clone();
        Rc::new(move |window, cx| entity.update(cx, |shelf, cx| shelf.step_back(window, cx)))
    };
    let no = {
        let back = back.clone();
        pill(
            format!("{}-cancel", ask.id),
            None,
            t(cx, keys::common::CANCEL),
            look,
            window,
            cx,
        )
        .when(!busy, |el| {
            el.on_click(move |_, window, cx| back(window, cx))
        })
    };
    let yes = pill(
        format!("{}-confirm", ask.id),
        None,
        ask.yes,
        Pill {
            main: true,
            ink: ask.danger.then_some(p.danger),
            ..look
        },
        window,
        cx,
    )
    .when(!busy, |el| {
        el.on_click(move |_, window, cx| entity.update(cx, |shelf, cx| yes(shelf, window, cx)))
    });
    let content = div()
        .px(px(20.0))
        .pt(px(18.0))
        .pb(px(14.0))
        .flex()
        .flex_col()
        .child(
            div()
                .mb(px(8.0))
                .font_role(Role::Structure)
                .weight(weight::MEDIUM)
                .type_px(s.title, s.line_title)
                .text_color(p.ink(1).solid())
                .child(dr_ui::text::wrapped(ask.title.to_string())),
        )
        .children(ask.body.into_iter().map(|line| {
            div()
                .mb(px(6.0))
                .font_role(Role::Ui)
                .type_px(s.body, s.line_body)
                .text_color(p.ink(2).solid())
                .child(dr_ui::text::wrapped(line.to_string()))
        }))
        .children(failed(shelf, window, cx))
        .child(
            div()
                .mt(px(14.0))
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(10.0))
                .child(no)
                .child(yes),
        );
    touch::sheet(ask.id, content, back, window, cx)
}

/// What went wrong with the last write.
fn failed(shelf: &Shelf, window: &Window, cx: &App) -> Option<AnyElement> {
    let key = shelf.failure()?;
    Some(failure(t(cx, key), window, cx))
}

pub(crate) fn failure(text: SharedString, window: &Window, cx: &App) -> AnyElement {
    let theme = Theme::of(window, cx);
    let (p, s) = (theme.palette, theme.scale);
    div()
        .py(px(4.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .font_role(Role::Ui)
        .type_px(s.secondary, s.line_body)
        .text_color(p.danger.solid())
        .child(sand::icon(Icon::StatusWarning, 15.0, p.danger.solid()))
        .child(div().flex_1().min_w_0().child(text))
        .into_any_element()
}

// The pages.

/// The open dialog on a phone: a page over the shelf, a card over the page it
/// was asked from.
pub(crate) fn dialog(
    shelf: &Shelf,
    window: &mut Window,
    cx: &mut Context<Shelf>,
) -> Option<AnyElement> {
    let state = shelf.open_dialog()?;
    Some(match state {
        DialogState::Create(modal) => modal.clone().into_any_element(),
        DialogState::Edit {
            book,
            name,
            summary,
        } => {
            let title = tf(
                cx,
                keys::project_picker::desk::form::EDIT_TITLE,
                &[("name", &name_of(&book.name, cx))],
            );
            let fields = [
                (
                    t(cx, keys::all_projects::NAME_LABEL),
                    name.clone().into_any_element(),
                ),
                (
                    t(cx, keys::project_picker::desk::form::SUMMARY_LABEL),
                    summary.clone().into_any_element(),
                ),
            ];
            edit_page(shelf, title, fields, window, cx)
        }
        DialogState::Deleted => deleted_page(shelf, window, cx),
        DialogState::Templates => templates_page(shelf, window, cx),
        DialogState::Modules => modules_page(shelf, window, cx),
        DialogState::Trash { book } => {
            let mut body = vec![trash_body(book, cx)];
            if dr_shell::account::is_signed_in(cx) {
                body.push(t(cx, keys::shell_ui::HOSTED_TRASH_NOTE));
            }
            let ask = Ask {
                id: "shelf-trash",
                title: tf(
                    cx,
                    keys::project_picker::desk::TRASH_TITLE,
                    &[("name", &name_of(&book.name, cx))],
                ),
                body,
                yes: t(
                    cx,
                    if shelf.is_busy() {
                        keys::project_picker::trash::MOVING
                    } else {
                        keys::project_picker::trash::CONFIRM
                    },
                ),
                danger: false,
            };
            question(shelf, ask, Shelf::confirm_trash, window, cx)
        }
        DialogState::Purge { book } => {
            let body = if dr_shell::account::is_signed_in(cx) {
                keys::shell_ui::HOSTED_PURGE_NOTE
            } else {
                keys::project_picker::trash::PERMANENT_BODY
            };
            let ask = Ask {
                id: "shelf-purge",
                title: tf(
                    cx,
                    keys::project_picker::desk::trash_list::CONFIRM_TITLE,
                    &[("name", &name_of(&book.name, cx))],
                ),
                body: vec![t(cx, body)],
                yes: t(
                    cx,
                    if shelf.is_busy() {
                        keys::project_picker::delete::DELETING
                    } else {
                        keys::project_picker::trash::DELETE_NOW
                    },
                ),
                danger: true,
            };
            let page = deleted_page(shelf, window, cx);
            over(page, question(shelf, ask, Shelf::confirm_purge, window, cx))
        }
        DialogState::DeleteTemplate { template } => {
            let title = tf(
                cx,
                keys::project_templates::DELETE_TITLE,
                &[("name", &template.name)],
            );
            let ask = delete(shelf, "shelf-delete-template", title, cx);
            let page = templates_page(shelf, window, cx);
            over(
                page,
                question(shelf, ask, Shelf::confirm_delete_template, window, cx),
            )
        }
        DialogState::DeleteModule { module } => {
            let title = tf(
                cx,
                keys::module_bench::DELETE_TITLE,
                &[("name", &module.name)],
            );
            let ask = delete(shelf, "shelf-delete-module", title, cx);
            let page = modules_page(shelf, window, cx);
            over(
                page,
                question(shelf, ask, Shelf::confirm_delete_module, window, cx),
            )
        }
    })
}

fn over(page: AnyElement, card: AnyElement) -> AnyElement {
    div()
        .absolute()
        .inset_0()
        .child(page)
        .child(card)
        .into_any_element()
}

fn delete(shelf: &Shelf, id: &'static str, title: SharedString, cx: &App) -> Ask {
    Ask {
        id,
        title,
        body: Vec::new(),
        yes: t(
            cx,
            if shelf.is_busy() {
                keys::project_picker::delete::DELETING
            } else {
                keys::common::DELETE
            },
        ),
        danger: true,
    }
}

/// A page over the shelf; its way back closes it.
fn page(id: &'static str, name: SharedString, cx: &mut Context<Shelf>) -> touch::Page {
    let entity = cx.entity();
    touch::Page::new(
        id,
        name,
        t(cx, keys::shell_ui::BACK_PLAIN),
        move |window, cx| entity.update(cx, |shelf, cx| shelf.close_dialog(window, cx)),
    )
}

/// A page's scrolling body.
pub(crate) fn body(id: &'static str, cx: &App) -> gpui::Stateful<Div> {
    scroll_y(id)
        .size_full()
        .px(px(SIDE))
        .pt(px(6.0))
        .pb(px(touch::edge(cx) + 10.0))
        .child(touch::settles(id))
}

/// The words over a group of a page.
pub(crate) fn heading(text: SharedString, first: bool, window: &Window, cx: &App) -> Div {
    let theme = Theme::of(window, cx);
    let (p, s) = (theme.palette, theme.scale);
    div()
        .mx(px(2.0))
        .mt(px(if first { 4.0 } else { 20.0 }))
        .mb(px(8.0))
        .font_role(Role::Structure)
        .type_px(s.secondary, s.line_body)
        .text_color(p.ink(3).solid())
        .child(text)
}

fn edit_page(
    shelf: &Shelf,
    title: SharedString,
    fields: [(SharedString, AnyElement); 2],
    window: &mut Window,
    cx: &mut Context<Shelf>,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let (p, s) = (theme.palette, theme.scale);
    let busy = shelf.is_busy();
    let entity = cx.entity();
    let save = pill(
        "shelf-form-submit",
        None,
        t(
            cx,
            if busy {
                keys::common::SAVING
            } else {
                keys::common::SAVE
            },
        ),
        Pill {
            main: true,
            ink: Some(p.accent),
            off: busy,
            ..Pill::default()
        },
        window,
        cx,
    )
    .when(!busy, |el| {
        el.on_click(move |_, window, cx| {
            entity.update(cx, |shelf, cx| shelf.submit_form(window, cx))
        })
    });
    let content = body("shelf-form-body", cx)
        .children(fields.into_iter().map(|(label, field)| {
            div()
                .mb(px(14.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .mx(px(2.0))
                        .font_role(Role::Ui)
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.ink(3).solid())
                        .child(label),
                )
                .child(field)
        }))
        .children(failed(shelf, window, cx))
        .child(div().mt(px(4.0)).flex().flex_row().child(save));
    page("shelf-form", title, cx).render(content, window, cx)
}

/// Recently Deleted: each project with the days it has left, to bring back
/// or delete now.
fn deleted_page(shelf: &Shelf, window: &mut Window, cx: &mut Context<Shelf>) -> AnyElement {
    let theme = Theme::of(window, cx);
    let (p, s) = (theme.palette, theme.scale);
    let trashed = shelf
        .data
        .as_ref()
        .map(|d| d.trashed.clone())
        .unwrap_or_default();
    let busy = shelf.is_busy();
    let lead = t(
        cx,
        if trashed.is_empty() {
            keys::all_projects::TRASH_EMPTY
        } else {
            keys::all_projects::TRASH_SUB
        },
    );
    let mut rows = Vec::with_capacity(trashed.len());
    for book in trashed {
        // Days left rounded up, 「即将永久删除」 at 0, as on the desktop.
        let left = match book.days_left {
            Some(days) if days > 0 => tp(
                cx,
                keys::project_picker::trash::EXPIRES_IN,
                days as u64,
                &[],
            ),
            _ => t(cx, keys::project_picker::trash::EXPIRES_SOON),
        };
        let look = Pill {
            height: 40.0,
            off: busy,
            ..Pill::default()
        };
        let (back, gone) = (cx.entity(), cx.entity());
        let id = book.id.clone();
        let restore = pill(
            format!("shelf-restore-{}", book.id),
            None,
            t(cx, keys::project_picker::trash::RESTORE),
            look,
            window,
            cx,
        )
        .when(!busy, |el| {
            el.on_click(move |_, window, cx| {
                back.update(cx, |shelf, cx| shelf.restore(&id, window, cx))
            })
        });
        let ask = book.clone();
        let purge = pill(
            format!("shelf-purge-{}", book.id),
            None,
            t(cx, keys::project_picker::trash::DELETE_NOW),
            Pill {
                ink: Some(p.danger),
                ..look
            },
            window,
            cx,
        )
        .when(!busy, |el| {
            el.on_click(move |_, window, cx| {
                gone.update(cx, |shelf, cx| shelf.ask_purge(ask.clone(), window, cx))
            })
        });
        let request = shelf
            .art
            .as_ref()
            .and_then(|a| a.trashed.get(&book.id).cloned());
        let selector = format!("shelf-trashed-{}", book.id);
        rows.push(glass::surface(
            Ground::flat(p.paper),
            paper::slip_box(ElementId::Name(selector.clone().into()), p)
                .debug_selector(move || selector)
                .mb(px(12.0))
                .p(px(14.0))
                .flex_row()
                .gap(px(16.0))
                .child(picture(
                    format!("shelf-trashed-cover-{}", book.id),
                    &book.id,
                    request,
                    (66.0, 88.0),
                    window,
                    cx,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .truncate()
                                .font_role(Role::Structure)
                                .weight(weight::MEDIUM)
                                .type_px(s.heading, s.line_title)
                                .text_color(p.ink(1).solid())
                                .child(name_of(&book.name, cx)),
                        )
                        .child(
                            div()
                                .mt(px(2.0))
                                .font_role(Role::Ui)
                                .tabular_nums()
                                .type_px(s.caption, s.line_caption)
                                .text_color(p.ink(3).solid())
                                .child(left),
                        )
                        .child(
                            div()
                                .mt_auto()
                                .pt(px(12.0))
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .gap(px(10.0))
                                .child(restore.flex_none().px(px(15.0)))
                                .child(purge.flex_none().px(px(15.0))),
                        ),
                ),
        ));
    }
    let content = body("shelf-deleted-body", cx)
        .child(
            div()
                .mx(px(2.0))
                .mt(px(4.0))
                .mb(px(12.0))
                .font_role(Role::Ui)
                .type_px(s.secondary, s.line_body)
                .text_color(p.ink(3).solid())
                .child(lead),
        )
        // The question over the page says its own failure.
        .when(
            matches!(shelf.open_dialog(), Some(DialogState::Deleted)),
            |el| el.children(failed(shelf, window, cx)),
        )
        .children(rows);
    page(
        "shelf-deleted",
        t(cx, keys::project_picker::desk::trash_list::TITLE),
        cx,
    )
    .render(content, window, cx)
}

/// My templates: a tap on one opens its card (edit, export, delete).
fn templates_page(shelf: &Shelf, window: &mut Window, cx: &mut Context<Shelf>) -> AnyElement {
    let now = format::now_ms();
    let entity = cx.entity();
    let templates = shelf
        .data
        .as_ref()
        .map(|d| d.templates.clone())
        .unwrap_or_default();
    let mut rows = Vec::with_capacity(templates.len());
    for template in templates {
        // Kept in seconds.
        let when = template
            .updated_at
            .or(template.created_at)
            .map(|at| format::ago(at.saturating_mul(1000), now, cx));
        let name: SharedString = template.name.clone().into();
        let line = row(
            format!("shelf-template-{}", template.id),
            Icon::Layers,
            name.clone(),
            when,
            Icon::More,
            window,
            cx,
        );
        let entity = entity.clone();
        rows.push(
            HoverCard::new(
                ElementId::Name(format!("shelf-template-hc-{}", template.id).into()),
                line,
                move |window, cx| crate::templates::template_card(&template, &entity, window, cx),
            )
            .pressable(name)
            .into_any_element(),
        );
    }
    let list = (!rows.is_empty()).then(|| slip("shelf-templates-list", rows, window, cx));
    let content = body("shelf-templates-body", cx).children(list);
    page(
        "shelf-templates",
        t(cx, keys::project_templates::MY_TEMPLATES),
        cx,
    )
    .render(content, window, cx)
}

/// My modules: a tap on one opens its workbench, a finger held on it its card
/// (what it looks like, edit, export, delete).
fn modules_page(shelf: &Shelf, window: &mut Window, cx: &mut Context<Shelf>) -> AnyElement {
    let entity = cx.entity();
    let modules = shelf
        .data
        .as_ref()
        .map(|d| d.modules.clone())
        .unwrap_or_default();
    let mut rows = Vec::with_capacity(modules.len());
    for (module, value) in modules {
        let (edit, id) = (entity.clone(), module.id.clone());
        let line = row(
            format!("shelf-module-{}", module.id),
            Icon::Stitched,
            module.name.clone().into(),
            None,
            Icon::ChevronRight,
            window,
            cx,
        )
        .on_click(move |_, window, cx| {
            edit.update(cx, |shelf, cx| shelf.edit_module(&id, window, cx))
        });
        let entity = entity.clone();
        rows.push(
            HoverCard::new(
                ElementId::Name(format!("shelf-module-hc-{}", module.id).into()),
                line,
                move |window, cx| {
                    crate::modules::module_card(&module, value.as_ref(), &entity, window, cx)
                },
            )
            .into_any_element(),
        );
    }
    let list = (!rows.is_empty()).then(|| slip("shelf-modules-list", rows, window, cx));
    let content = body("shelf-modules-body", cx).children(list);
    page("shelf-modules", t(cx, keys::module_bench::MY_MODULES), cx).render(content, window, cx)
}
