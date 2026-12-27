//! The rounds at the paper's lower right (the timeline's, and ⋯ left of it),
//! and the cards the phone's shell opens across the window's foot: what can
//! be done to the page in front (⋯), and its outline.

use std::rc::Rc;

use dr_i18n::keys;
use dr_ui::{
    Theme,
    components::MenuItem,
    fonts::Role,
    glass::{self, Ground, Kind, Mode, Spec, Tone},
    sand::{self, Icon},
    style::DrStyled,
    tokens::surface,
    touch,
};
use dr_workspace::journal::JournalEntry;
use gpui::{
    AnyElement, App, Context, ElementId, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};

use super::super::{Workspace, outline, page_actions, title_of, undo};
use super::stand::Stand;
use super::{ROUND, ROUND_APART, ROUND_SIDE};
use crate::actions::ToggleImmersiveWriting;
use crate::nav::Target;
use crate::settings::registry as r;
use crate::strings::t;

/// How far the rounds over the paper's foot are from what is under them.
pub(super) const ROUND_UP: f32 = 4.0;

/// How far from the paper's right the round at `place` stands, the corner's
/// first: over the foot row's own.
fn round_right(place: usize) -> f32 {
    ROUND_SIDE + place as f32 * (ROUND + ROUND_APART)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Card {
    /// ⋯: the page's toggles and actions.
    Page,
    Outline,
}

impl Workspace {
    pub(super) fn show_card(&mut self, card: Option<Card>, cx: &mut Context<Self>) {
        self.phone.card = card;
        if card == Some(Card::Page) {
            self.read_next_undo(cx);
        }
        cx.notify();
    }
}

/// Whether the page has prose or an entry of its own to act on.
pub(super) fn has_actions(target: Option<&Target>, cx: &App) -> bool {
    target.is_some_and(|target| {
        !crate::pages::without_corner_tools(target, cx)
            && (crate::book::doc_of(target).is_some()
                || matches!(target, Target::Entry { .. })
                || target.is_book())
    })
}

/// How one of the rounds looks.
struct Look {
    id: &'static str,
    icon: Icon,
    label: SharedString,
    /// Which it is from the corner.
    place: usize,
    selected: bool,
    dim: bool,
}

fn round(
    ws: &Workspace,
    look: Look,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let p = Theme::of(window, cx).palette;
    let cover = super::cover(ws, p);
    let id = look.id;
    div()
        .absolute()
        .right(px(round_right(look.place)))
        .bottom(px(
            ws.phone.foot_up + ROUND_UP - ws.phone.ways.around.aside()
        ))
        // The press is the button's, not the text's under it, and the text
        // does not show through it.
        .occlude()
        .rounded_full()
        .bg(cover)
        .opacity(if look.dim {
            super::super::chrome::MOON_DIM
        } else {
            ws.phone.ways.around.faded()
        })
        .child(
            glass::glass_box(
                id,
                Kind::Rest,
                Mode::default(),
                look.selected,
                Spec::new(Tone::Clear, ROUND / 2.0).ground(Ground::Uneven),
                window,
                cx,
            )
            .debug_selector(move || id.into())
            .size(px(ROUND))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .role(gpui::Role::Button)
            .aria_label(look.label)
            .on_click(move |_, window, cx| on_click(window, cx))
            .child(sand::icon(
                look.icon,
                22.0,
                p.ink(if look.selected { 1 } else { 2 }).solid(),
            )),
        )
        .child(touch::fixed())
        .into_any_element()
}

/// What stands at the paper's lower right: the timeline's button, and left of
/// it ⋯ on a page that has something to do. They stand on the timeline as it
/// comes up.
pub(super) fn corner(
    ws: &Workspace,
    stand: Stand,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Vec<AnyElement> {
    let mut rounds = Vec::new();
    if ws.phone.ways.around.faded() <= 0.0 {
        return rounds;
    }
    if ws.has_bottom_view(cx) {
        let shown = matches!(stand, Stand::Foot | Stand::FootFull);
        let label = if shown {
            keys::v3_shell::COLLAPSE_TIMELINE
        } else {
            keys::v3_shell::EXPAND_TIMELINE
        };
        let entity = cx.entity();
        let look = Look {
            id: "phone-timeline-toggle",
            icon: Icon::Bamboo,
            label: t(cx, label),
            place: 0,
            selected: shown,
            dim: false,
        };
        let turn = move |window: &mut Window, cx: &mut App| {
            let to = if shown { Stand::Paper } else { Stand::Foot };
            entity.update(cx, |ws, cx| ws.stand_at(to, window, cx))
        };
        rounds.push(round(ws, look, turn, window, cx));
    }
    if has_actions(ws.nav.current(), cx) {
        let entity = cx.entity();
        let look = Look {
            id: "phone-more",
            icon: Icon::More,
            label: t(cx, keys::editor_top_bar::actions::MORE),
            place: rounds.len(),
            selected: false,
            dim: false,
        };
        let open = move |_: &mut Window, cx: &mut App| {
            entity.update(cx, |ws, cx| ws.show_card(Some(Card::Page), cx))
        };
        rounds.push(round(ws, look, open, window, cx));
    }
    rounds
}

/// How much of the paper's foot the rounds at its right take.
pub(super) fn corner_width(ws: &Workspace, cx: &App) -> f32 {
    let rounds =
        usize::from(ws.has_bottom_view(cx)) + usize::from(has_actions(ws.nav.current(), cx));
    round_right(rounds)
}

/// The way out of immersive writing, in the rounds' corner.
pub(super) fn leave_immersion(
    ws: &Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let look = Look {
        id: "phone-leave-immersion",
        icon: Icon::Incense,
        label: t(cx, keys::immersive_writing::LEAVE),
        place: 0,
        selected: false,
        dim: true,
    };
    let leave = |window: &mut Window, cx: &mut App| {
        window.dispatch_action(Box::new(ToggleImmersiveWriting), cx)
    };
    round(ws, look, leave, window, cx)
}

/// The open card, if one is.
pub(super) fn layer(
    ws: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let card = ws.phone.card?;
    let content = match card {
        Card::Page => page_card(ws, window, cx),
        Card::Outline => outline_card(ws, window, cx),
    };
    let Some(content) = content else {
        ws.phone.card = None;
        return None;
    };
    let entity = cx.entity();
    let close: touch::Close =
        Rc::new(move |_, cx| entity.update(cx, |ws, cx| ws.show_card(None, cx)));
    let id = match card {
        Card::Page => "phone-page-card",
        Card::Outline => "phone-outline-card",
    };
    Some(touch::sheet(id, content, close, window, cx))
}

fn hairline(theme: &Theme) -> gpui::Div {
    div()
        .mx(px(16.0))
        .h(px(surface::HAIRLINE))
        .bg(theme.palette.local_hairline())
}

/// A card's first line: the name of what it is about.
fn title(name: SharedString, theme: &Theme) -> gpui::Div {
    div()
        .px(px(20.0))
        .pt(px(16.0))
        .pb(px(8.0))
        .truncate()
        .font_role(Role::Structure)
        .type_px(theme.scale.title, theme.scale.line_title)
        .text_color(theme.palette.ink(1).solid())
        .child(name)
}

/// One of the four along the page card's top.
fn tool(
    id: &'static str,
    icon: Icon,
    label: SharedString,
    on: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let (p, s) = (theme.palette, theme.scale);
    let ink = p.ink(if on { 1 } else { 3 }).solid();
    glass::glass_box(
        id,
        Kind::Hidden,
        Mode::default(),
        on,
        Spec::new(Tone::Clear, 14.0),
        window,
        cx,
    )
    .debug_selector(move || id.into())
    .flex_1()
    .min_w_0()
    .h(px(58.0))
    .rounded(px(14.0))
    .flex()
    .flex_col()
    .items_center()
    .justify_center()
    .gap(px(4.0))
    .role(gpui::Role::Button)
    .aria_label(label.clone())
    .on_click(move |_, window, cx| on_click(window, cx))
    .child(sand::icon(icon, 22.0, ink))
    .child(
        div()
            .max_w_full()
            .truncate()
            .font_role(Role::Ui)
            .type_px(s.caption, s.line_caption)
            .text_color(ink)
            .child(label),
    )
    .into_any_element()
}

/// Turns one of the author's on-or-off settings over.
fn flip(key: &'static str) -> impl Fn(&mut Window, &mut App) + 'static {
    move |_, cx| {
        let next = !crate::Settings::read(cx).bool(key);
        crate::Settings::update(cx, |file| {
            let _ = file.set(key, next.into(), None);
        });
    }
}

fn page_card(
    ws: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let theme = Theme::of(window, cx);
    let target = ws.nav.current().cloned()?;
    let entity = cx.entity();
    let to_outline = entity.clone();
    let leave = entity.clone();
    let settings = crate::Settings::read(cx);
    let (links, comments) = (
        settings.bool(r::ENTITY_LINK_INTERACTIVE),
        settings.bool(r::COMMENT_MARKS_VISIBLE),
    );
    let tools = div()
        .p(px(8.0))
        .flex()
        .flex_row()
        .gap(px(4.0))
        .child(tool(
            "phone-tool-outline",
            Icon::TocRaked,
            t(cx, keys::editor_outline::ARIA),
            false,
            move |_, cx| to_outline.update(cx, |ws, cx| ws.show_card(Some(Card::Outline), cx)),
            window,
            cx,
        ))
        .child(tool(
            "phone-tool-links",
            Icon::KnotLinks,
            t(cx, keys::phone::LINKS),
            links,
            flip(r::ENTITY_LINK_INTERACTIVE),
            window,
            cx,
        ))
        .child(tool(
            "phone-tool-comments",
            Icon::Comment,
            t(cx, keys::v3_review::COMMENT_BUTTON),
            comments,
            flip(r::COMMENT_MARKS_VISIBLE),
            window,
            cx,
        ))
        .child(tool(
            "phone-tool-immersive",
            Icon::Incense,
            t(cx, keys::immersive_writing::ENTER),
            false,
            move |window, cx| {
                leave.update(cx, |ws, cx| ws.show_card(None, cx));
                window.dispatch_action(Box::new(ToggleImmersiveWriting), cx);
            },
            window,
            cx,
        ));
    let mut card = div().pb(px(8.0)).flex().flex_col().child(tools);
    // Where ⋯ was tapped.
    let more = round_right(usize::from(ws.has_bottom_view(cx)));
    if let Some(last) = ws.next_undo(cx) {
        card = card
            .child(hairline(&theme))
            .child(undo_row(ws, &last, &entity, cx));
    }
    let host = crate::pages::PageMenuHost {
        workspace: cx.weak_entity(),
        library: ws.library.clone(),
        book_id: ws.book_id.clone(),
        book: ws.book.clone(),
    };
    let mut sections = page_actions::page_actions(&entity, &host, &target, cx);
    sections.retain(|section| !section.items.is_empty());
    // The order of the entry's own card (`v3/card/phone.rs`): the status it
    // has in one line, what can be done, last what deletes.
    sections.sort_by_key(|section| section.title.is_none());
    for section in sections {
        card = card.child(hairline(&theme));
        if let Some(name) = section.title {
            let values = section
                .items
                .into_iter()
                .map(|item| (item.label, item.checked, Some(item.run)))
                .collect();
            card = card.child(div().py(px(4.0)).child(crate::v3::card::choice_line(
                "phone-page-card",
                name,
                values,
                &theme,
                cx,
            )));
            continue;
        }
        let mut rows = div().px(px(8.0)).py(px(4.0)).flex().flex_col();
        for item in section.items {
            let entity = entity.clone();
            let run = item.run.clone();
            let danger = item.danger;
            let row = MenuItem::new(ElementId::Name(item.id.clone()), item.icon, item.label)
                .checked(item.checked)
                .on_click(move |e, window, cx| {
                    entity.update(cx, |ws, cx| ws.show_card(None, cx));
                    // The card's foot came up over ⋯: a second tap there puts
                    // the card away, and never deletes the page.
                    let from_right = f32::from(window.viewport_size().width - e.position().x);
                    if !(danger && (more..=more + ROUND).contains(&from_right)) {
                        run(window, cx);
                    }
                });
            rows = rows.child(if item.danger { row.danger() } else { row });
        }
        card = card.child(rows);
    }
    Some(card.into_any_element())
}

/// 「撤销」: the author's last step in the book, which is said under it. What
/// is written in the text is the keyboard row's to undo.
fn undo_row(
    ws: &Workspace,
    last: &JournalEntry,
    entity: &Entity<Workspace>,
    cx: &App,
) -> gpui::Div {
    let (entity, seq) = (entity.clone(), last.seq);
    let mut row = MenuItem::new(
        "phone-page-undo",
        Icon::Rotate,
        t(cx, keys::shell_ui::MENU_UNDO),
    )
    .on_click(move |_, _, cx| {
        entity.update(cx, |ws, cx| {
            ws.show_card(None, cx);
            ws.undo_in_book(false, Some(seq), None, cx);
        });
    });
    if let Some(step) = undo::step(last, &ws.book, cx) {
        row = row.description(step);
    }
    div().px(px(8.0)).py(px(4.0)).child(row)
}

fn outline_card(
    ws: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let theme = Theme::of(window, cx);
    let (p, s) = (theme.palette, theme.scale);
    let target = ws.nav.current().cloned()?;
    let owner = cx.entity_id();
    let rows = outline::rows(ws, owner, &target, window, cx)?;
    let reading = rows.active();
    let least = rows.entries.iter().map(|e| e.level).min().unwrap_or(0);
    let entity = cx.entity();
    let mut list = div().px(px(8.0)).pb(px(10.0)).flex().flex_col();
    for (i, entry) in rows.entries.iter().enumerate() {
        let depth = f32::from(entry.level - least).min(4.0);
        let on = reading == Some(i);
        let go = rows.way(i);
        let entity = entity.clone();
        list = list.child(
            div()
                .id(ElementId::Name(format!("phone-outline-{i}").into()))
                .debug_selector(move || format!("phone-outline-{i}"))
                .h(px(s.row_height))
                .pl(px(12.0 + 18.0 * depth))
                .pr(px(12.0))
                .flex()
                .items_center()
                .role(gpui::Role::Button)
                .font_role(Role::Structure)
                .type_px(s.body, s.line_body)
                .text_color(p.ink(if on { 1 } else { 3 }).solid())
                .when(on, |el| el.weight(dr_ui::fonts::weight::MEDIUM))
                .on_click(move |_, window, cx| {
                    entity.update(cx, |ws, cx| ws.show_card(None, cx));
                    go(window, cx);
                })
                .child(div().min_w_0().truncate().child(entry.text.clone())),
        );
    }
    let name = title_of(&ws.book, &target, cx);
    Some(
        div()
            .flex()
            .flex_col()
            .child(title(name, &theme))
            .child(list)
            .into_any_element(),
    )
}
