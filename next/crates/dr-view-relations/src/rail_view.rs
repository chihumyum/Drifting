//! How the 「关系」 rail is drawn (the prototype's third version): the head
//! row, the cards, their rows, the ＋ list.

use std::collections::HashSet;
use std::rc::Rc;

use dr_i18n::keys;
use dr_model::v3::{RelationDirection, RelationSide};
use dr_shell::strings::{t, tf, tp};
use dr_ui::{
    Theme, anim,
    components::{
        Button, InlineEdit, Layer, Menu, MenuItem, PanelIconButton, Place, RowIcon, ScopeToggle,
        float, paper, scroll_y,
    },
    fonts::{Role, weight},
    glass::{self, Kind, Mode, Spec, Tone},
    linked,
    sand::{self, Icon, KindMark},
    style::DrStyled as _,
    tokens::{radius, space, surface},
};
use gpui::{
    AnyElement, Bounds, ClickEvent, Context, ElementId, Entity, Focusable as _,
    InteractiveElement as _, IntoElement, ListOffset, MouseButton, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, canvas, div,
    list, prelude::FluentBuilder as _, px, size,
};

use crate::rail::{Card, DraftRow, RelItemKey, RelationsRail, RowKey, shown_text};
use crate::rail_phone::Held;

/// A phone's least button, and the line its names stand on.
const HIT: f32 = 44.0;

/// How high a row's line of names is; a finger's row is one of them and 2
/// at each side.
fn line_height(touch: bool) -> f32 {
    if touch { HIT - 4.0 } else { 24.0 }
}

/// Cards with more than this many rows are flattened into row-level items in
/// `gpui::list` so a single relation type with hundreds of rows still renders
/// in O(visible rows).
const FLATTEN_CARD_ROWS: usize = 12;

#[derive(Clone)]
enum RelListItem {
    WholeCard(usize),
    CardHead {
        card_ix: usize,
        has_rows: bool,
    },
    StoredRow {
        card_ix: usize,
        row_ix: usize,
        is_last: bool,
    },
    DraftRow {
        card_ix: usize,
        draft_ix: usize,
        is_last: bool,
    },
}

pub struct RailHead {
    pub(crate) rail: Entity<RelationsRail>,
    /// How many cards the rail shows, counted once until it changes.
    shown: Option<usize>,
    _sub: Subscription,
}

impl RailHead {
    pub fn new(rail: Entity<RelationsRail>, cx: &mut Context<Self>) -> RailHead {
        let sub = cx.observe(&rail, |head, _, cx| {
            head.shown = None;
            cx.notify();
        });
        RailHead {
            rail,
            shown: None,
            _sub: sub,
        }
    }
}

impl Render for RailHead {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let rail = theme.density.rail();
        let (shown, current, filter_field) = {
            let r = self.rail.read(cx);
            let shown = *self.shown.get_or_insert_with(|| r.cards().len());
            (shown, r.current_only(), r.filter_field.clone())
        };
        let count = tp(
            cx,
            keys::v5_relations::KINDS,
            shown as u64,
            &[("count", &shown)],
        );
        let (on_scope, on_new) = (self.rail.clone(), self.rail.clone());
        let phone = dr_ui::touch::is_phone(cx);
        if phone && self.rail.read(cx).finding {
            return self.phone_finding(window, cx);
        }
        let trailing = div()
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(rail.item_gap))
            .when(phone, |el| el.child(self.phone_find(cx)))
            .child(
                ScopeToggle::new(
                    "relations-current",
                    t(cx, keys::review_panel::scopes::CURRENT),
                    current,
                )
                .on_change(move |on, _, cx| {
                    on_scope.update(cx, |rail, cx| rail.set_current_only(on, cx));
                }),
            )
            .child(
                PanelIconButton::new("relations-new", Icon::Plus)
                    .label(t(cx, keys::v5_relations::NEW_RELATION))
                    .on_click(move |_, window, cx| {
                        on_new.update(cx, |rail, cx| rail.new_card(window, cx));
                    }),
            );
        if phone {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_between()
                .child(self.phone_tabs(cx))
                .child(trailing)
                .into_any_element();
        }
        div()
            .size_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(rail.item_gap))
            .child(
                div()
                    .flex_none()
                    .whitespace_nowrap()
                    .font_role(Role::Ui)
                    .weight(weight::MEDIUM)
                    .type_px(s.micro, s.line_micro)
                    .text_color(p.ink(3).solid())
                    .child(count),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(div().w_full().max_w(px(260.0)).child(filter_field)),
            )
            .child(trailing)
            .into_any_element()
    }
}

fn direction_icon(direction: RelationDirection) -> Icon {
    match direction {
        RelationDirection::Directed => Icon::ArrowForward,
        RelationDirection::Symmetric => Icon::BothWays,
    }
}

/// The flash of a revealed row: the accent at 26 % for the first third,
/// then fading out (the prototype's `flash`).
fn flash_alpha(t: f32) -> f32 {
    if t < 0.35 {
        0.26
    } else {
        0.26 * (1.0 - (t - 0.35) / 0.65).max(0.0)
    }
}

/// How wide the wash under a side's ＋ fades in from nothing.
const WASH_FADE: f32 = 12.0;

/// The ground a row's ＋ or × lies on where it covers a name or its mark:
/// the flat colour under the rail (the glass ground being painted), with
/// the row's own hover tint while the pointer is on it, fading in over the
/// first `fade` px so the names under it thin out instead of being cut.
/// No shadow.
fn wash(hovered: bool, fade: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            let p = Theme::of(window, cx).palette;
            let ground = match glass::current_ground() {
                Some(glass::Ground::Flat { inside, .. }) => inside,
                _ => p.desk,
            };
            let fade = px(fade).min(bounds.size.width);
            let ramp = Bounds::new(bounds.origin, size(fade, bounds.size.height));
            let rest = Bounds::new(
                bounds.origin + gpui::point(fade, px(0.0)),
                size(bounds.size.width - fade, bounds.size.height),
            );
            let mut layers = vec![ground.solid()];
            if hovered {
                layers.push(p.wash_hover());
            }
            for color in layers {
                let clear = gpui::Hsla { a: 0.0, ..color };
                window.paint_quad(gpui::fill(
                    ramp,
                    gpui::linear_gradient(
                        90.0,
                        gpui::linear_color_stop(clear, 0.0),
                        gpui::linear_color_stop(color, 1.0),
                    ),
                ));
                window.paint_quad(gpui::fill(rest, color));
            }
        },
    )
    .absolute()
    .inset_0()
}

impl Render for RelationsRail {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        if self.graph_alone(cx)
            && dr_shell::relations::pending_reveal(&self.book().id, cx).is_some()
        {
            // A row to be seen is in the list.
            self.set_graph_tab(false, cx);
        }
        if self.graph_alone(cx) {
            return self.render_graph_alone(window, cx);
        }
        let cards_data = self.cards();
        let graph_fill = self.shows_graph(cx).then(|| {
            self.hand_to_graph(&cards_data, window, cx);
            self.render_graph_fill()
        });

        let visible_row_ids: HashSet<&str> = cards_data
            .iter()
            .flat_map(|c| c.rows.iter().map(|r| r.id.as_str()))
            .collect();
        let pending_reveal = self.check_pending_reveal(&visible_row_ids, cx);

        let mut items: Vec<(RelItemKey, RelListItem)> = Vec::new();
        let mut reveal_item_ix = None;
        for (card_ix, card) in cards_data.iter().enumerate() {
            let card_key = card
                .relation
                .as_ref()
                .map_or_else(|| "new".into(), |r| r.id.clone());
            let total_rows = card.rows.len() + card.drafts.len();
            if total_rows <= FLATTEN_CARD_ROWS {
                if let Some((ref target_row, _)) = pending_reveal
                    && card.rows.iter().any(|r| &r.id == target_row)
                {
                    reveal_item_ix = Some(items.len());
                }
                items.push((
                    RelItemKey::WholeCard(card_key),
                    RelListItem::WholeCard(card_ix),
                ));
            } else {
                items.push((
                    RelItemKey::CardHead(card_key),
                    RelListItem::CardHead {
                        card_ix,
                        has_rows: total_rows > 0,
                    },
                ));
                for (row_ix, row) in card.rows.iter().enumerate() {
                    if let Some((ref target_row, _)) = pending_reveal
                        && &row.id == target_row
                    {
                        reveal_item_ix = Some(items.len());
                    }
                    let is_last = card.drafts.is_empty() && row_ix + 1 == card.rows.len();
                    items.push((
                        RelItemKey::StoredRow(row.id.clone()),
                        RelListItem::StoredRow {
                            card_ix,
                            row_ix,
                            is_last,
                        },
                    ));
                }
                for (draft_ix, draft) in card.drafts.iter().enumerate() {
                    let is_last = draft_ix + 1 == card.drafts.len();
                    items.push((
                        RelItemKey::DraftRow(draft.key),
                        RelListItem::DraftRow {
                            card_ix,
                            draft_ix,
                            is_last,
                        },
                    ));
                }
            }
        }

        let next_keys: Vec<RelItemKey> = items.iter().map(|(k, _)| k.clone()).collect();
        if self.list_keys != next_keys || self.list.item_count() != items.len() {
            // Scrolled down, the card on top stays in place when others
            // come or go above it; at the very top the list stays at the
            // top, so a card that arrives there (the author's own new one,
            // or one an Agent made) is seen.
            let mut top = self.list.logical_scroll_top();
            let at_top = top.item_ix == 0 && top.offset_in_item <= px(0.0);
            if !at_top
                && let Some(prev) = self.list_keys.get(top.item_ix)
                && let Some(ix) = next_keys.iter().position(|k| k == prev)
            {
                top.item_ix = ix;
            }
            top.item_ix = top.item_ix.min(items.len().saturating_sub(1));
            self.list.reset(items.len());
            self.list.scroll_to(top);
            self.list_keys = next_keys;
        }
        if std::mem::take(&mut self.list_to_top) {
            self.list.scroll_to(ListOffset::default());
        }
        if let (Some(ix), Some((row_id, serial))) = (reveal_item_ix, pending_reveal) {
            self.list.scroll_to(ListOffset {
                item_ix: ix,
                offset_in_item: px(0.0),
            });
            self.complete_reveal(row_id, serial, cx);
        }

        let r = theme.density.rail();
        let pad_x = r.pad_x;
        let picker = if theme.touch() {
            self.phone_sheet(window, cx)
        } else {
            self.picker_float(window, cx)
        };
        // What is on hides every card: say so.
        let nothing = cards_data.is_empty().then(|| {
            if !self.filter_query.trim().is_empty() {
                Some(keys::global_search::NO_RESULTS)
            } else {
                (self.current && self.page.is_some()).then_some(keys::v5_relations::NONE_HERE)
            }
        });
        let nothing = nothing.flatten().map(|words| {
            div()
                .debug_selector(|| "relations-nothing".into())
                .px(px(pad_x))
                .py(px(r.pad_y))
                .font_role(Role::Ui)
                .type_px(theme.scale.secondary, theme.scale.line_body)
                .text_color(p.ink(3).solid())
                .child(dr_ui::text::wrapped(t(cx, words)))
        });
        let cards_rc = Rc::new(cards_data);
        let items_rc = Rc::new(items);
        let total_items = items_rc.len();
        let rail_weak = cx.weak_entity();
        let list_view = div()
            .id("relations-list")
            .flex_1()
            .min_h_0()
            .w_full()
            .text_color(p.ink(1).solid())
            .children(nothing)
            .child(
                list(self.list.clone(), move |ix, window, cx| {
                    let Some(entity) = rail_weak.upgrade() else {
                        return div().into_any_element();
                    };
                    let pt = if ix == 0 { r.pad_y } else { 0.0 };
                    let el = entity.update(cx, |rail, cx| {
                        rail.render_list_item(
                            &cards_rc,
                            &items_rc[ix].1,
                            ix + 1 == total_items,
                            window,
                            cx,
                        )
                    });
                    div()
                        .w_full()
                        .px(px(pad_x))
                        .pt(px(pt))
                        .child(el)
                        .into_any_element()
                })
                .size_full(),
            );
        let cards_column = div().h_full().min_h_0().flex().flex_col().child(list_view);

        let body = if let Some(graph) = graph_fill {
            div()
                .size_full()
                .flex()
                .flex_row()
                .min_h_0()
                .child(graph)
                .child(div().w(px(1.0)).h_full().flex_none().bg(p.hairline()))
                .child(cards_column.w(px(320.0)).flex_none())
                .into_any_element()
        } else {
            cards_column.size_full().into_any_element()
        };

        let rename_focus = self
            .rename
            .as_ref()
            .filter(|r| !r.pending)
            .map(|r| r.field.focus_handle(cx));
        InlineEdit::wrap_outside_blur(
            div()
                .id("relations-rail")
                .track_focus(&self.focus)
                .size_full()
                .relative()
                .role(gpui::Role::Group)
                .aria_label(t(cx, keys::v5_relations::TAB))
                .child(body)
                .children(picker),
            rename_focus,
        )
        .into_any_element()
    }
}

impl RelationsRail {
    /// The graph in the list's place on a phone. What it shows is read again
    /// only when something here changed: it draws a frame for every step of a
    /// finger.
    fn render_graph_alone(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let accent = Theme::of(window, cx).palette.accent;
        if self.graph_has != Some(accent) {
            let cards = self.cards();
            self.hand_to_graph(&cards, window, cx);
            self.graph_has = Some(accent);
        }
        div()
            .id("relations-rail")
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .role(gpui::Role::Group)
            .aria_label(t(cx, keys::v5_relations::TAB))
            .child(self.render_graph_fill())
            .into_any_element()
    }

    fn is_card_hovered(&self, card: &Card, key: &str) -> bool {
        if self.hover_card.as_deref() == Some(key) {
            return true;
        }
        match &self.hover {
            Some(RowKey::Stored(id)) => card.rows.iter().any(|r| &r.id == id),
            Some(RowKey::Draft(k)) => card.drafts.iter().any(|d| &d.key == k),
            None => false,
        }
    }

    fn render_list_item(
        &self,
        cards: &[Card],
        item: &RelListItem,
        is_last_overall: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let r = theme.density.rail();
        let card_gap = if is_last_overall {
            r.pad_y + 6.0
        } else {
            r.card_gap
        };
        let flat_border = |hovered: bool| {
            if hovered {
                p.glass_clear.alpha(0.48)
            } else {
                p.hairline()
            }
        };
        match item {
            RelListItem::WholeCard(card_ix) => div()
                .w_full()
                .pb(px(card_gap))
                .child(self.card(cards[*card_ix].clone(), window, cx))
                .into_any_element(),
            RelListItem::CardHead { card_ix, has_rows } => {
                let card = &cards[*card_ix];
                let key: SharedString = card
                    .relation
                    .as_ref()
                    .map_or("new".into(), |r| r.id.clone().into());
                let hovered = self.is_card_hovered(card, key.as_ref());
                let hover_key = key.clone();
                let mut body = div()
                    .flex()
                    .flex_col()
                    .gap(px(r.row_gap))
                    .child(self.card_head(card, hovered, window, cx));
                if let Some(desc) = self.card_description(card, window, cx) {
                    body = body.child(desc);
                }
                let mut box_el = div()
                    .id(ElementId::Name(format!("relations-card-{key}-wrap").into()))
                    .w_full()
                    .px(px(r.card_pad_x))
                    .pt(px(r.card_pad_y))
                    .pb(px(if *has_rows {
                        r.row_gap
                    } else {
                        r.card_pad_y + 2.0
                    }))
                    .rounded_t(px(radius::MD))
                    .when(!has_rows, |el| {
                        el.rounded_b(px(radius::MD)).border_b(px(surface::HAIRLINE))
                    })
                    .border_t(px(surface::HAIRLINE))
                    .border_l(px(surface::HAIRLINE))
                    .border_r(px(surface::HAIRLINE))
                    .border_color(flat_border(hovered))
                    .text_color(p.ink(1).solid())
                    .on_hover(cx.listener(move |rail, hovered: &bool, _, cx| {
                        if *hovered
                            && (dr_ui::touch::is_phone(cx)
                                || dr_ui::scroll_activity::is_scrolling(cx))
                        {
                            return;
                        }
                        let now = hovered.then(|| hover_key.to_string());
                        if *hovered || rail.hover_card.as_deref() == Some(hover_key.as_ref()) {
                            rail.hover_card = now;
                            cx.notify();
                        }
                    }))
                    .child(body);
                if !has_rows {
                    box_el = box_el.mb(px(card_gap));
                }
                box_el.into_any_element()
            }
            RelListItem::StoredRow {
                card_ix,
                row_ix,
                is_last,
            } => {
                let card = &cards[*card_ix];
                let key = card.relation.as_ref().map_or("new", |r| r.id.as_str());
                let hovered = self.is_card_hovered(card, key);
                let row = &card.rows[*row_ix];
                let direction = card
                    .relation
                    .as_ref()
                    .map_or(RelationDirection::Directed, |r| r.direction);
                let inner = self.stored_row(card, row, direction, window, cx);
                div()
                    .w_full()
                    .px(px(r.card_pad_x))
                    .py(px(2.0))
                    .when(*is_last, |el| {
                        el.pb(px(r.card_pad_y + 2.0))
                            .rounded_b(px(radius::MD))
                            .border_b(px(surface::HAIRLINE))
                            .mb(px(card_gap))
                    })
                    .border_l(px(surface::HAIRLINE))
                    .border_r(px(surface::HAIRLINE))
                    .border_color(flat_border(hovered))
                    .child(inner)
                    .into_any_element()
            }
            RelListItem::DraftRow {
                card_ix,
                draft_ix,
                is_last,
            } => {
                let card = &cards[*card_ix];
                let key = card.relation.as_ref().map_or("new", |r| r.id.as_str());
                let hovered = self.is_card_hovered(card, key);
                let draft = &card.drafts[*draft_ix];
                let direction = card
                    .relation
                    .as_ref()
                    .map_or(RelationDirection::Directed, |r| r.direction);
                let inner = self.draft_row(card, draft, direction, window, cx);
                div()
                    .w_full()
                    .px(px(r.card_pad_x))
                    .py(px(2.0))
                    .when(*is_last, |el| {
                        el.pb(px(r.card_pad_y + 2.0))
                            .rounded_b(px(radius::MD))
                            .border_b(px(surface::HAIRLINE))
                            .mb(px(card_gap))
                    })
                    .border_l(px(surface::HAIRLINE))
                    .border_r(px(surface::HAIRLINE))
                    .border_color(flat_border(hovered))
                    .child(inner)
                    .into_any_element()
            }
        }
    }

    fn card(&self, card: Card, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let r = theme.density.rail();
        let key: SharedString = card
            .relation
            .as_ref()
            .map_or("new".into(), |r| r.id.clone().into());
        let id = |part: &str| ElementId::Name(format!("relations-card-{key}-{part}").into());
        let hovered = self.hover_card.as_deref() == Some(key.as_ref());
        let direction = card
            .relation
            .as_ref()
            .map_or(RelationDirection::Directed, |r| r.direction);
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(r.row_gap))
            .child(self.card_head(&card, hovered, window, cx));
        if let Some(desc) = self.card_description(&card, window, cx) {
            body = body.child(desc);
        }
        for row in &card.rows {
            body = body.child(self.stored_row(&card, row, direction, window, cx));
        }
        for d in &card.drafts {
            body = body.child(self.draft_row(&card, d, direction, window, cx));
        }
        let hover_key = key.clone();
        div()
            .id(id("wrap"))
            .w_full()
            .on_hover(cx.listener(move |rail, hovered: &bool, _, cx| {
                if *hovered && dr_ui::touch::is_phone(cx) {
                    return;
                }
                let now = hovered.then(|| hover_key.to_string());
                if *hovered || rail.hover_card.as_deref() == Some(hover_key.as_ref()) {
                    rail.hover_card = now;
                    cx.notify();
                }
            }))
            .child(
                glass::glass_box(
                    id("card"),
                    Kind::Surface,
                    Mode::default(),
                    false,
                    Spec::new(Tone::Clear, radius::MD),
                    window,
                    cx,
                )
                .relative()
                .w_full()
                .px(px(r.card_pad_x))
                .pt(px(r.card_pad_y))
                .pb(px(r.card_pad_y + 2.0))
                .text_color(p.ink(1).solid())
                .child(body),
            )
            .into_any_element()
    }

    fn card_head(
        &self,
        card: &Card,
        hovered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let relation = card.relation.as_ref();
        let rel_id = relation.map(|r| r.id.clone());
        let key = rel_id.clone().unwrap_or_else(|| "new".into());
        let id = |part: &str| ElementId::Name(format!("relations-card-{key}-{part}").into());
        let renaming = self
            .rename
            .as_ref()
            .filter(|r| r.relation.as_deref() == rel_id.as_deref());
        let name: AnyElement = match renaming {
            Some(r) => paper::flat_surface(
                p.page,
                div()
                    .w(px(140.0))
                    .h(px(24.0))
                    .px(px(6.0))
                    .flex()
                    .items_center()
                    .rounded(px(radius::SM))
                    .font_role(Role::Prose)
                    .weight(weight::SEMIBOLD)
                    .type_px(s.secondary, s.line_body)
                    .child(r.field.clone()),
            )
            .into_any_element(),
            None => {
                let name = relation.map(|r| r.name.clone()).unwrap_or_default();
                let target = rel_id.clone();
                InlineEdit::display_trigger(id("name"), name.clone(), &theme, Role::Prose, true)
                    .role(gpui::Role::Button)
                    .aria_label(SharedString::from(name))
                    .on_click(cx.listener(move |rail, _, window, cx| {
                        rail.start_rename(target.clone(), window, cx);
                    }))
                    .into_any_element()
            }
        };
        let direction = relation.map_or(RelationDirection::Directed, |r| r.direction);
        let dir_target = rel_id.clone();
        let dir_color = if relation.is_some() {
            p.ink(2)
        } else {
            p.ink(3)
        }
        .solid();
        let dir = glass::glass_box(
            id("direction"),
            Kind::Rest,
            Mode {
                disabled: relation.is_none(),
                ..Mode::default()
            },
            false,
            Spec::new(Tone::Clear, radius::SM),
            window,
            cx,
        )
        .min_w(px(if theme.touch() { 44.0 } else { 30.0 }))
        .h(px(if theme.touch() { 36.0 } else { 26.0 }))
        .px(px(6.0))
        .flex()
        .items_center()
        .justify_center()
        .role(gpui::Role::Button)
        .aria_label(t(cx, keys::v5_relations::DIRECTION))
        .when(relation.is_some(), |d| d.cursor_pointer())
        .child(sand::icon(direction_icon(direction), 12.0, dir_color))
        .on_click(cx.listener(move |rail, _, _, cx| {
            if let Some(id) = &dir_target {
                rail.toggle_direction(id, cx);
            }
        }));
        let count = relation.map(|r| r.pair_count).unwrap_or(0);
        let add_target = rel_id.clone();
        let mut head = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .min_h(px(if theme.touch() { 44.0 } else { 26.0 }))
            .relative()
            .debug_selector({
                let head = id("head");
                move || head.to_string()
            })
            .child(name)
            .child(dir)
            .child(
                div()
                    .id(id("pairs"))
                    .font_role(Role::Index)
                    .tabular_nums()
                    .type_px(s.label, s.line_caption)
                    .text_color(p.ink(4).solid())
                    .role(gpui::Role::Label)
                    .aria_label(tp(
                        cx,
                        keys::v5_relations::PAIRS,
                        count as u64,
                        &[("count", &count)],
                    ))
                    .child(SharedString::from(count.to_string())),
            )
            .child(div().flex_1());
        // On a phone these are in the held head's card.
        if hovered
            && !theme.touch()
            && let Some(relation) = relation
        {
            // No description yet: its pencil sits on this line with the
            // card's other buttons, so nothing below moves.
            let describing = self
                .describe
                .as_ref()
                .is_some_and(|d| d.relation == relation.id);
            if relation.description.text.trim().is_empty() && !describing {
                let start = relation.id.clone();
                head = head.child(
                    PanelIconButton::new(id("describe"), Icon::Edit)
                        .label(t(cx, keys::v5_relations::DESCRIPTION))
                        .on_click(cx.listener(move |rail, _, window, cx| {
                            rail.start_describe(&start, window, cx);
                        })),
                );
            }
            if card.rows.is_empty() && card.drafts.is_empty() {
                let del_target = rel_id.clone();
                head = head.child(
                    PanelIconButton::new(id("delete-card"), Icon::Trash)
                        .label(t(cx, keys::common::DELETE))
                        .on_click(cx.listener(move |rail, _, _, cx| {
                            if let Some(id) = &del_target {
                                rail.delete_relation(id, cx);
                            }
                        })),
                );
            }
            head = head.child(
                PanelIconButton::new(id("add-row"), Icon::Plus)
                    .label(t(cx, keys::v5_relations::ADD_ROW))
                    .on_click(cx.listener(move |rail, _, _, cx| {
                        if let Some(id) = &add_target {
                            rail.add_row(id, cx);
                        }
                    })),
            );
        }
        if let Some(id) = rel_id.filter(|_| renaming.is_none()) {
            head = head.children(self.holds(Held::Card(id), cx));
        }
        let failed = renaming.is_some_and(|r| r.failed);
        div()
            .flex()
            .flex_col()
            .child(head)
            .when(failed, |d| {
                d.child(self.save_failed(&key, "name", window, cx))
            })
            .into_any_element()
    }

    /// 「未能保存」 and 「重试」 under something that did not save, as under
    /// an entry's title.
    fn save_failed(
        &self,
        key: &str,
        part: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let line = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(space::S3))
            .font_role(Role::Ui)
            .type_px(theme.scale.caption, theme.scale.line_caption)
            .text_color(theme.palette.danger.solid());
        // Nothing to try again: the relation is not in the book any more.
        if self.gone.contains(key) {
            return line
                .child(t(cx, keys::v5_relations::GONE))
                .into_any_element();
        }
        line.child(t(cx, keys::k4_pages::SAVE_FAILED))
            .child(
                Button::new(
                    ElementId::Name(format!("relations-card-{key}-{part}-retry").into()),
                    t(cx, keys::markdown_share::RETRY),
                )
                .small()
                .text()
                .on_click(cx.listener(|rail, _, window, cx| rail.retry(window, cx))),
            )
            .into_any_element()
    }

    fn card_description(
        &self,
        card: &Card,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let relation = card.relation.as_ref()?;
        let rel = relation.id.clone();
        let id = |part: &str| ElementId::Name(format!("relations-card-{rel}-{part}").into());
        if let Some(d) = self.describe.as_ref().filter(|d| d.relation == relation.id) {
            let failed = d.failed;
            return Some(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(paper::flat_surface(
                        p.page,
                        div()
                            .w_full()
                            .px(px(4.0))
                            .py(px(2.0))
                            .rounded(px(radius::SM))
                            .border(px(surface::HAIRLINE))
                            .border_color(p.hairline())
                            .font_role(Role::Ui)
                            .type_px(s.caption, s.line_body)
                            .text_color(p.ink(2).solid())
                            .child(d.area.clone()),
                    ))
                    .when(failed, |el| {
                        el.child(self.save_failed(&rel, "description", window, cx))
                    })
                    .into_any_element(),
            );
        }
        let start = relation.id.clone();
        // A card with no description yet offers one from its head's line
        // (the pencil there): nothing opens a line under the head when the
        // pointer comes, so the cards below stay put.
        if relation.description.text.trim().is_empty() {
            return None;
        }
        let open = self.entry_opener(cx);
        Some(
            div()
                .id(id("description"))
                .w_full()
                .px(px(2.0))
                .cursor_text()
                .font_role(Role::Ui)
                .type_px(s.caption, s.line_body)
                .text_color(p.ink(3).solid())
                .role(gpui::Role::Button)
                .aria_label(t(cx, keys::v5_relations::DESCRIPTION))
                .child(
                    linked::linked(id("description-text"), shown_text(&relation.description))
                        .on_open(move |target, window, cx| open(target, window, cx)),
                )
                .on_click(cx.listener(move |rail, _, window, cx| {
                    rail.start_describe(&start, window, cx);
                }))
                .into_any_element(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn row(
        &self,
        card: &Card,
        key: RowKey,
        left: &[String],
        right: &[String],
        direction: RelationDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let rel = card
            .relation
            .as_ref()
            .map(|r| r.id.clone())
            .unwrap_or_default();
        let slug = match &key {
            RowKey::Stored(id) => id.clone(),
            RowKey::Draft(k) => format!("draft-{k}"),
        };
        let id = |part: &str| ElementId::Name(format!("relations-row-{slug}-{part}").into());
        let hovered = self.hover.as_ref() == Some(&key);
        // A row still missing a side keeps its ＋ and bin in their places.
        let bare = left.is_empty() || right.is_empty();
        // 2026-12-06 author: the hover controls stay on the row's own line
        // and fade in and out; where there is no room they cover the first
        // line's names. Nothing makes room for them, so the panel does not
        // move under the pointer.
        let (level, fading) = self.row_controls_level(&key, theme.reduce_motion);
        anim::keep_going(fading, window);
        // No pointer comes near a phone's row: its card has them.
        let touch = theme.touch();
        let controls = level > 0.003 && !touch;
        let line = line_height(touch);
        let flash = match &key {
            RowKey::Stored(row) => self.flash_of(row),
            RowKey::Draft(_) => None,
        };
        if let Some(t) = flash {
            anim::keep_going(t < 1.0, window);
        }
        let side = |members: &[String],
                    side: RelationSide,
                    window: &mut Window,
                    cx: &mut Context<Self>| {
            let which = match side {
                RelationSide::Left => "left",
                RelationSide::Right => "right",
            };
            let side_selector = format!("relations-row-{slug}-{which}");
            let mut el = div()
                .debug_selector(move || side_selector)
                .relative()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_x(px(4.0))
                .gap_y(px(2.0));
            let shown = controls.then_some((level, hovered));
            for entry in members {
                el = el.child(self.chip(&key, &slug, entry, shown, window, cx));
            }
            if !rel.is_empty() {
                if bare {
                    el = el.child(self.plus(&key, &slug, &rel, side, window, cx));
                } else if let Some((level, hovered)) = shown {
                    el = el.child(
                        div()
                            .absolute()
                            .top_0()
                            .right_0()
                            .h(px(line))
                            .pl(px(WASH_FADE))
                            .flex()
                            .items_center()
                            .opacity(level)
                            .child(wash(hovered, WASH_FADE))
                            .child(self.plus(&key, &slug, &rel, side, window, cx)),
                    );
                }
            }
            el
        };
        let left_el = side(left, RelationSide::Left, window, cx);
        let right_el = side(right, RelationSide::Right, window, cx);
        let hover_key = key.clone();
        let delete_key = key.clone();
        let swap_key = key.clone();
        let swappable = direction == RelationDirection::Directed && !bare;
        let row_selector = format!("relations-row-{slug}");
        let mut row = div()
            .id(id("row"))
            .debug_selector(move || row_selector)
            .relative()
            .flex()
            .flex_row()
            .items_start()
            .gap(px(6.0))
            .pl(px(6.0))
            // The bin's (and a one-way row's swap button's) room is kept
            // whether the pointer is on the row or not.
            .pr(px(match (touch, bare, swappable) {
                (true, true, _) => HIT,
                (true, false, _) => 6.0,
                (false, _, true) => 44.0,
                (false, _, false) => 22.0,
            }))
            .py(px(if touch { 2.0 } else { 4.0 }))
            .mx(px(-6.0))
            .rounded(px(3.0))
            .role(gpui::Role::Group)
            .when(hovered, |d| d.bg(p.wash_hover()))
            .when_some(flash, |d, t| d.bg(p.accent.alpha(flash_alpha(t))))
            .on_hover(cx.listener(move |rail, hovered: &bool, _, cx| {
                if *hovered {
                    if touch || dr_ui::scroll_activity::is_scrolling(cx) {
                        return;
                    }
                    rail.set_hover(Some(hover_key.clone()), cx);
                } else if rail.hover.as_ref() == Some(&hover_key) {
                    rail.set_hover(None, cx);
                }
            }))
            .child(left_el)
            .child({
                let arrow_selector = format!("relations-row-{slug}-arrow");
                div()
                    .debug_selector(move || arrow_selector)
                    .flex_none()
                    .h(px(line))
                    .px(px(2.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(sand::icon(
                        direction_icon(direction),
                        12.0,
                        p.ink(3).solid(),
                    ))
            })
            .child(right_el);
        if swappable && controls {
            row = row.child(
                div()
                    .id(id("swap"))
                    .absolute()
                    .right(px(22.0))
                    .top(px(6.0))
                    .size(px(20.0))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .opacity(level)
                    .cursor_pointer()
                    .hover(|s| s.bg(p.wash_hover()))
                    .role(gpui::Role::Button)
                    .aria_label(t(cx, keys::v5_relations::DIRECTION))
                    .child(sand::icon(Icon::Swap, 11.0, p.ink(4).solid()))
                    .on_click(cx.listener(move |rail, _, _, cx| {
                        rail.swap_row(&swap_key, cx);
                    })),
            );
        }
        if bare || controls {
            row = row.child(
                div()
                    .id(id("delete"))
                    .absolute()
                    .right(px(0.0))
                    .top(px(if touch { 2.0 } else { 6.0 }))
                    .size(px(if touch { line } else { 20.0 }))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(!bare, |d| d.opacity(level))
                    .cursor_pointer()
                    .hover(|s| s.bg(p.wash_hover()))
                    .role(gpui::Role::Button)
                    .aria_label(t(cx, keys::v5_relations::DELETE_ROW))
                    .child(sand::icon(
                        Icon::Trash,
                        if touch { 16.0 } else { 11.0 },
                        p.ink(4).solid(),
                    ))
                    .on_click(cx.listener(move |rail, _, _, cx| {
                        rail.delete_row(&delete_key, cx);
                    })),
            );
        }
        row = row.children(self.holds(Held::Row(key.clone()), cx));
        row.into_any_element()
    }

    fn stored_row(
        &self,
        card: &Card,
        row: &dr_workspace::commands::v3::relations::RowInfo,
        direction: RelationDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = RowKey::Stored(row.id.clone());
        let line = self.row(card, key, &row.left, &row.right, direction, window, cx);
        let taken = self.swap_taken.as_ref().filter(|(id, _)| id == &row.id);
        let Some((_, pair)) = taken else {
            return line;
        };
        let why = self.duplicate_line(&format!("row-{}", row.id), pair, direction, window, cx);
        div()
            .flex()
            .flex_col()
            .child(line)
            .child(why)
            .into_any_element()
    }

    /// 「…」已经在另一行里, under the row that would have said it again.
    fn duplicate_line(
        &self,
        row: &str,
        pair: &crate::rail::DuplicatePair,
        direction: RelationDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = |id: &str| {
            self.entry_look(id)
                .map(|entry| entry.title)
                .unwrap_or_default()
        };
        let left = title(&pair.left);
        let right = title(&pair.right);
        let arrow = if direction == RelationDirection::Symmetric {
            "↔"
        } else {
            "→"
        };
        let pair = format!("{left} {arrow} {right}");
        let message = tf(cx, keys::v5_relations::DUPLICATE_PAIR, &[("pair", &pair)]);
        let selector = format!("relations-{row}-duplicate");
        div()
            .id(ElementId::Name(selector.clone().into()))
            .debug_selector(move || selector.clone())
            .role(gpui::Role::Status)
            .aria_label(message.clone())
            .text_color(Theme::of(window, cx).palette.danger.solid())
            .child(message)
            .into_any_element()
    }

    fn draft_row(
        &self,
        card: &Card,
        d: &DraftRow,
        direction: RelationDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = d.key;
        let gone = d.relation.as_ref().is_some_and(|r| self.gone.contains(r));
        let duplicate = d
            .duplicate
            .as_ref()
            .map(|pair| self.duplicate_line(&format!("draft-{key}"), pair, direction, window, cx));
        div()
            .flex()
            .flex_col()
            .child(self.row(
                card,
                RowKey::Draft(key),
                &d.left,
                &d.right,
                direction,
                window,
                cx,
            ))
            .children(duplicate)
            .when(gone, |el| {
                el.child(
                    div()
                        .id("relations-draft-gone")
                        .debug_selector(move || format!("relations-draft-{key}-gone"))
                        .role(gpui::Role::Status)
                        .aria_label(t(cx, keys::v5_relations::GONE))
                        .text_color(Theme::of(window, cx).palette.danger.solid())
                        .child(t(cx, keys::v5_relations::GONE)),
                )
            })
            .when(d.failed && !gone, |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(space::S3))
                        .text_color(Theme::of(window, cx).palette.danger.solid())
                        .child(t(cx, keys::k4_pages::SAVE_FAILED))
                        .child(
                            Button::new(
                                ElementId::Name(format!("relations-draft-{key}-retry").into()),
                                t(cx, keys::markdown_share::RETRY),
                            )
                            .small()
                            .text()
                            .on_click(cx.listener(move |rail, _, _, cx| rail.retry_draft(key, cx))),
                        ),
                )
            })
            .into_any_element()
    }

    /// One name in a row: its entry's mark and title, opening it. While the
    /// row's controls show (`controls`: how far faded in, and whether the
    /// pointer is on the row) a × lies over the end of the name on a wash
    /// of the row's ground, taking no room of its own.
    fn chip(
        &self,
        row: &RowKey,
        slug: &str,
        entry: &str,
        controls: Option<(f32, bool)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let id =
            |part: &str| ElementId::Name(format!("relations-row-{slug}-{entry}-{part}").into());
        let Some(look) = self.entry_look(entry) else {
            return div().into_any_element();
        };
        let open = self.entry_opener(cx);
        let target = entry.to_owned();
        let remove_row = row.clone();
        let remove_entry = entry.to_owned();
        // A name longer than its side of the row is cut with an ellipsis
        // there (the whole name stays the button's accessible name): it never
        // runs under the arrow or into the other side.
        let chip_selector = format!("relations-row-{slug}-{entry}-chip");
        div()
            .debug_selector(move || chip_selector)
            .relative()
            .max_w_full()
            .min_w_0()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .h(px(line_height(theme.touch())))
            .px(px(2.0))
            .rounded(px(radius::MD))
            .child(
                div()
                    .id(id("open"))
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(5.0))
                    .cursor_pointer()
                    .font_role(Role::Ui)
                    .type_px(s.secondary, s.line_body)
                    .text_color(p.ink(1).solid())
                    .role(gpui::Role::Button)
                    .aria_label(look.title.clone())
                    .child(
                        div().flex_none().child(
                            KindMark::new(id("mark"), look.mark)
                                .color(p.ink(3))
                                .scale(10.0 / sand::MARK_SLOT),
                        ),
                    )
                    .child(div().min_w_0().truncate().child(look.title.clone()))
                    .on_click(move |_, window, cx| open(&target, window, cx)),
            )
            // The × takes the place of the name's kind mark while the row's
            // controls show, so it never lies under the side's ＋ at the end
            // of the line and the name stays whole. Its click stops there:
            // the name under it does not open.
            .when_some(controls, |d, (level, hovered)| {
                let remove_selector = format!("relations-row-{slug}-{entry}-remove");
                d.child(
                    div()
                        .id(id("remove"))
                        .debug_selector(move || remove_selector)
                        .absolute()
                        .top_0()
                        .left_0()
                        .h(px(24.0))
                        .w(px(14.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .opacity(level)
                        .cursor_pointer()
                        .role(gpui::Role::Button)
                        .aria_label(tf(
                            cx,
                            keys::v5_relations::REMOVE_ENTRY,
                            &[("name", &look.title.as_ref())],
                        ))
                        .child(wash(hovered, 0.0))
                        .child(sand::icon(Icon::Close, 10.0, p.ink(4).solid()))
                        .on_click(cx.listener(move |rail, _, _, cx| {
                            cx.stop_propagation();
                            rail.remove_entry(&remove_row, &remove_entry, cx);
                        })),
                )
            })
            .into_any_element()
    }

    /// A side's ＋: the `@` list of the book's entries.
    fn plus(
        &self,
        row: &RowKey,
        slug: &str,
        relation: &str,
        side: RelationSide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let which = match side {
            RelationSide::Left => "left",
            RelationSide::Right => "right",
        };
        let (row, relation) = (row.clone(), relation.to_owned());
        let selector = format!("relations-row-{slug}-add-{which}");
        div()
            .id(ElementId::Name(selector.clone().into()))
            .debug_selector(move || selector)
            .size(px(if theme.touch() {
                line_height(true)
            } else {
                20.0
            }))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(p.wash_hover()))
            .role(gpui::Role::Button)
            .aria_label(t(cx, keys::v5_relations::ADD_ENTRY))
            .child(sand::icon(
                Icon::Plus,
                if theme.touch() { 16.0 } else { 11.0 },
                p.ink(4).solid(),
            ))
            .on_click(cx.listener(move |rail, e: &ClickEvent, window, cx| {
                // It may lie over the end of a name: that name does not open.
                cx.stop_propagation();
                let at = e.position();
                let anchor = Bounds::new(at, size(px(1.0), px(1.0)));
                rail.open_picker(row.clone(), &relation, side, anchor, window, cx);
            }))
            .into_any_element()
    }

    /// The entries of the open ＋ list.
    pub(crate) fn pick_rows(&self, cx: &mut Context<Self>) -> Vec<MenuItem> {
        (self.picker_items().into_iter().take(60).enumerate())
            .map(|(ix, item)| {
                let target = item.target.clone();
                let id = ElementId::Name(format!("relations-pick-{ix}").into());
                let row = match item.mark {
                    Some(mark) => MenuItem::new(id, RowIcon::Mark(mark, None), item.label.clone()),
                    None => MenuItem::plain(id, item.label.clone()),
                }
                .on_click(cx.listener(move |rail, _, window, cx| {
                    rail.pick(&target, window, cx);
                }));
                match item.detail {
                    Some(d) => row.trailing(d),
                    None => row,
                }
            })
            .collect()
    }

    /// The open ＋ list, floating under the ＋.
    fn picker_float(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let picker = self.picker.as_ref()?;
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let field = paper::flat_surface(
            p.page,
            div()
                .mx(px(8.0))
                .mb(px(6.0))
                .h(px(30.0))
                .px(px(10.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .rounded(px(radius::SM))
                .font_role(Role::Ui)
                .type_px(s.body, s.line_body)
                .text_color(p.ink(1).solid())
                .child(
                    div()
                        .font_role(Role::Index)
                        .type_px(s.caption, s.line_caption)
                        .text_color(p.ink(4).solid())
                        .child("@"),
                )
                .child(div().flex_1().min_w_0().child(picker.field.clone())),
        );
        let mut list = scroll_y("relations-pick-list")
            .max_h(px(196.0))
            .flex()
            .flex_col();
        for row in self.pick_rows(cx) {
            list = list.child(row);
        }
        let menu = Menu::new("relations-pick")
            .exactly(220.0)
            .child(field)
            .child(list);
        Some(
            float(
                Place::below(picker.anchor, 6.0),
                Layer::Popover,
                div()
                    .on_mouse_down_out(cx.listener(|rail, _, _, cx| rail.close_picker(cx)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(menu),
            )
            .into_any_element(),
        )
    }
}
