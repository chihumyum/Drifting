//! The 「关系」 rail on a phone (`docs/rust-rewrite/phone.md`). Its head has two
//! Tabs, the list and the graph, and a button that turns the row into the
//! field that looks for relations. What a pointer brings up on a row or a
//! card's head is in the card of a held one; the ＋ list is a card over the
//! keyboard.
use std::rc::Rc;

use dr_i18n::keys;
use dr_model::v3::{RelationDirection, RelationSide};
use dr_shell::strings::{t, tf};
use dr_ui::{
    Theme,
    components::{IconButton, MenuItem, PanelIconButton, Segmented, menu, paper, scroll_y},
    fonts::Role,
    sand::Icon,
    style::DrStyled as _,
    tokens::radius,
    touch,
};
use gpui::{
    AnyElement, Bounds, Context, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, Window, div, px,
};

use crate::rail::{RelationsRail, RowKey};
use crate::rail_view::RailHead;

/// What a finger is held on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Held {
    Card(String),
    Row(RowKey),
}

/// The rows of the ＋ list a card shows at a time.
const PICK_ROWS: f32 = 5.5;

impl RelationsRail {
    /// Laid over a row or a card's head.
    pub(crate) fn holds(
        &self,
        what: Held,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let rail = cx.weak_entity();
        touch::is_phone(cx).then(|| {
            touch::on_hold(move |_, _, cx| {
                let _ = rail.update(cx, |rail, cx| {
                    rail.held = Some(what.clone());
                    cx.notify();
                });
            })
        })
    }

    /// The card over the rail: the ＋ list, or what can be done to what is
    /// held.
    pub(crate) fn phone_sheet(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let rail = cx.weak_entity();
        let close: touch::Close = Rc::new(move |_, cx| {
            let _ = rail.update(cx, |rail, cx| {
                rail.held = None;
                rail.close_picker(cx);
            });
        });
        if self.picker.is_some() {
            let list = self.pick_list(window, cx)?;
            return Some(touch::sheet("relations-pick", list, close, window, cx));
        }
        let content = match self.held.clone()? {
            Held::Card(id) => self.held_card(&id, cx),
            Held::Row(key) => self.held_row(&key, window, cx),
        };
        let Some(content) = content else {
            // What was held is gone.
            self.held = None;
            return None;
        };
        Some(touch::sheet("relations-held", content, close, window, cx))
    }

    /// One thing done to what is held, and the card goes.
    fn held_item(
        &self,
        id: impl Into<SharedString>,
        icon: Icon,
        label: SharedString,
        run: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> MenuItem {
        MenuItem::new(id.into(), icon, label).on_click(cx.listener(move |rail, _, window, cx| {
            rail.held = None;
            run(rail, window, cx);
            cx.notify();
        }))
    }

    fn held_card(&self, id: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let card = (self.cards().into_iter())
            .find(|card| card.relation.as_ref().is_some_and(|r| r.id == id))?;
        let of = || id.to_owned();
        let mut list = div().py(px(6.0)).flex().flex_col();
        let relation = of();
        list = list.child(self.held_item(
            "relations-held-add-row",
            Icon::Plus,
            t(cx, keys::v5_relations::ADD_ROW),
            move |rail, _, cx| rail.add_row(&relation, cx),
            cx,
        ));
        let relation = of();
        list = list.child(self.held_item(
            "relations-held-describe",
            Icon::Edit,
            t(cx, keys::v5_relations::DESCRIPTION),
            move |rail, window, cx| rail.start_describe(&relation, window, cx),
            cx,
        ));
        if card.rows.is_empty() && card.drafts.is_empty() {
            let relation = of();
            list = list.child(self.held_item(
                "relations-held-delete",
                Icon::Trash,
                t(cx, keys::common::DELETE),
                move |rail, _, cx| rail.delete_relation(&relation, cx),
                cx,
            ));
        }
        Some(list.into_any_element())
    }

    /// The row's two sides one under the other, what is between them, and
    /// the row itself.
    fn held_row(
        &self,
        key: &RowKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let p = Theme::of(window, cx).palette;
        let cards = self.cards();
        let (card, left, right) = cards.iter().find_map(|card| {
            match key {
                RowKey::Stored(id) => (card.rows.iter().find(|row| &row.id == id))
                    .map(|row| (row.left.clone(), row.right.clone())),
                RowKey::Draft(key) => (card.drafts.iter().find(|row| row.key == *key))
                    .map(|row| (row.left.clone(), row.right.clone())),
            }
            .map(|(left, right)| (card, left, right))
        })?;
        let relation = card.relation.as_ref();
        let bare = left.is_empty() || right.is_empty();
        let mut list = div().py(px(6.0)).flex().flex_col();
        for (side, members) in [(RelationSide::Left, &left), (RelationSide::Right, &right)] {
            let which = match side {
                RelationSide::Left => "left",
                RelationSide::Right => "right",
            };
            for entry in members {
                let Some(look) = self.entry_look(entry) else {
                    continue;
                };
                let name = look.title.as_ref();
                let (row, entry) = (key.clone(), entry.clone());
                list = list.child(self.held_item(
                    format!("relations-held-remove-{entry}"),
                    Icon::Close,
                    tf(cx, keys::v5_relations::REMOVE_ENTRY, &[("name", &name)]),
                    move |rail, _, cx| rail.remove_entry(&row, &entry, cx),
                    cx,
                ));
            }
            if let Some(relation) = relation {
                let (row, relation) = (key.clone(), relation.id.clone());
                list = list.child(self.held_item(
                    format!("relations-held-add-{which}"),
                    Icon::Plus,
                    t(cx, keys::v5_relations::ADD_ENTRY),
                    move |rail, window, cx| {
                        let anchor = Bounds::default();
                        rail.open_picker(row.clone(), &relation, side, anchor, window, cx);
                    },
                    cx,
                ));
            }
            list = list.child(menu::separator(p));
            let one_way = relation.is_some_and(|r| r.direction == RelationDirection::Directed);
            if side == RelationSide::Left && one_way && !bare {
                let row = key.clone();
                list = list
                    .child(self.held_item(
                        "relations-held-swap",
                        Icon::Swap,
                        t(cx, keys::v5_relations::SWAP_SIDES),
                        move |rail, _, cx| rail.swap_row(&row, cx),
                        cx,
                    ))
                    .child(menu::separator(p));
            }
        }
        let row = key.clone();
        list = list.child(self.held_item(
            "relations-held-delete-row",
            Icon::Trash,
            t(cx, keys::v5_relations::DELETE_ROW),
            move |rail, _, cx| rail.delete_row(&row, cx),
            cx,
        ));
        Some(list.into_any_element())
    }

    /// The ＋ list: its field, then the entries.
    fn pick_list(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let picker = self.picker.as_ref()?;
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let field = paper::flat_surface(
            p.page,
            div()
                .mx(px(10.0))
                .my(px(8.0))
                .h(px(s.row_height))
                .px(px(12.0))
                .flex()
                .items_center()
                .rounded(px(radius::SHEET))
                .font_role(Role::Ui)
                .type_px(s.body, s.line_body)
                .text_color(p.ink(1).solid())
                .child(div().flex_1().min_w_0().child(picker.field.clone())),
        );
        // Whole over the keyboard, whose room the card already keeps.
        let room = f32::from(window.viewport_size().height)
            - touch::head(cx)
            - touch::foot(cx)
            - s.row_height
            - 48.0;
        let mut list = scroll_y("relations-pick-list")
            .max_h(px((s.menu_row * PICK_ROWS).min(room.max(s.menu_row))))
            .pb(px(6.0))
            .flex()
            .flex_col();
        for row in self.pick_rows(cx) {
            list = list.child(row);
        }
        Some(
            div()
                .flex()
                .flex_col()
                .child(field)
                .child(list)
                .into_any_element(),
        )
    }
}

impl RailHead {
    /// The list or the graph, the first thing in the head.
    pub(crate) fn phone_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let rail = self.rail.clone();
        Segmented::new(
            "relations-tabs",
            [
                t(cx, keys::v5_files::VIEW_LIST),
                t(cx, keys::v5_relations::GRAPH),
            ],
            usize::from(rail.read(cx).graph_tab()),
        )
        .on_change(move |ix, _, cx| {
            rail.update(cx, |rail, cx| rail.set_graph_tab(ix == 1, cx));
        })
    }

    /// The button the field comes from, lit while it keeps some away.
    pub(crate) fn phone_find(&self, cx: &mut Context<Self>) -> AnyElement {
        let rail = self.rail.clone();
        let label = t(cx, keys::v5_relations::FIND);
        let find = move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut gpui::App| {
            rail.update(cx, |rail, cx| rail.start_finding(window, cx));
        };
        let button = if self.rail.read(cx).filter_query.trim().is_empty() {
            PanelIconButton::new("relations-find", Icon::Search)
                .label(label)
                .on_click(find)
                .into_any_element()
        } else {
            IconButton::new("relations-find", Icon::Search)
                .selected(true)
                .label(label)
                .on_click(find)
                .into_any_element()
        };
        div()
            .debug_selector(|| "relations-find".into())
            .flex_none()
            .child(button)
            .into_any_element()
    }

    /// The field over the whole row, and the way out of it.
    pub(crate) fn phone_finding(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let gap = Theme::of(window, cx).density.rail().item_gap;
        let (done, back) = (self.rail.clone(), self.rail.downgrade());
        div()
            .size_full()
            .flex()
            .items_center()
            .gap(px(gap))
            .child(
                div()
                    .debug_selector(|| "relations-find-field".into())
                    .flex_1()
                    .min_w_0()
                    .child(self.rail.read(cx).filter_field.clone()),
            )
            .child(
                div()
                    .debug_selector(|| "relations-find-done".into())
                    .flex_none()
                    // The field keeps the keyboard until the finger lifts: the
                    // row does not turn back under it.
                    .capture_any_mouse_down(|_, window, _| window.prevent_default())
                    .child(
                        PanelIconButton::new("relations-find-done", Icon::Close)
                            .label(t(cx, keys::common::CLOSE))
                            .on_click(move |_, window, cx| {
                                done.update(cx, |rail, cx| rail.stop_finding(window, cx));
                            }),
                    ),
            )
            .child(touch::closes_on_back(move |window, cx| {
                let _ = back.update(cx, |rail, cx| rail.stop_finding(window, cx));
            }))
            .into_any_element()
    }
}

impl RelationsRail {
    fn start_finding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finding = true;
        let field = self.filter_field.focus_handle(cx);
        window.focus(&field, cx);
        cx.notify();
    }

    /// All of them again, and the Tabs back in the head.
    fn stop_finding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finding = false;
        self.set_filter_query("", cx);
        window.blur(cx);
        window.dismiss_virtual_keyboard();
        cx.notify();
    }
}
