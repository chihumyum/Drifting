//! The islands' side of the detail card (`SuperElementIsland`).
//!
//! An element's card and the sheet it grows into are the shared
//! [`dr_view_peek::EntryPeek`]; this file builds what that card says about
//! an element from what the islands hold, and draws the islands' own small
//! card for an island (its members, a new element, opening it), whose
//! 「编辑」 borrows the same sheet.

use dr_i18n::keys::super_element as k_se;
use dr_i18n::keys::super_element::isles as k_isles;
use dr_i18n::keys::super_element::isles::detail as k_detail;
use dr_i18n::keys::super_element::isles::island as k_island;
use dr_shell::book::color_of;
use dr_shell::strings::{t, tf};
use dr_ui::Theme;
use dr_ui::components::{Button, paper};
use dr_ui::sand::{self, Icon, KindMark};
use dr_ui::style::DrStyled as _;
use dr_ui::tokens::{radius, surface};
use dr_view_peek::{Facts, PeekMode, Peer};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement, IntoElement, MouseButton, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};

use super::ElementOverview;
use crate::isles::isle_companions;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IslandSubject {
    Element(String),
    Island(String),
}

impl ElementOverview {
    pub fn island_subject(&self) -> Option<IslandSubject> {
        if let Some(eid) = &self.isle_focus
            && self.elements.iter().any(|e| &e.id == eid)
        {
            return Some(IslandSubject::Element(eid.clone()));
        }
        if let Some(iid) = &self.isle_island
            && (self.island_models.iter().any(|m| &m.island_id == iid)
                || self.book.v3().is_some_and(|v| v.entry(iid).is_some()))
        {
            return Some(IslandSubject::Island(iid.clone()));
        }
        None
    }

    pub(crate) fn subject_entry_id(&self) -> Option<String> {
        match self.island_subject()? {
            IslandSubject::Element(eid) => Some(eid),
            IslandSubject::Island(iid) => self
                .island_models
                .iter()
                .find(|m| m.island_id == iid)
                .map(|m| m.creation_level_id.clone())
                .unwrap_or_else(|| {
                    self.book
                        .v3()
                        .is_some_and(|v| v.entry(&iid).is_some())
                        .then_some(iid)
                }),
        }
    }

    /// What the shared card says about element `element_id`, from what the
    /// islands already hold: its island as where it lives, its island's
    /// colour when it has none of its own.
    pub(crate) fn element_facts(&self, element_id: &str, cx: &gpui::App) -> Option<Facts> {
        let element = self.elements.iter().find(|e| e.id == element_id)?;
        let home_model = self
            .island_models
            .iter()
            .find(|m| m.island_id == element.home_island_id);
        let cat_name = home_model
            .filter(|m| !m.is_uncategorized && !m.title.trim().is_empty())
            .map(|m| m.title.clone())
            .unwrap_or_else(|| t(cx, k_se::UNCATEGORIZED).to_string());
        let peer = |id: &str, count: u32| {
            let other = self.elements.iter().find(|e| e.id == id)?;
            Some(Peer {
                id: other.id.clone(),
                name: other.name.clone(),
                mark: other.sand_kind,
                color: self.element_color(other),
                count,
            })
        };
        let present = self.present_element_ids();
        let companions: Vec<Peer> =
            isle_companions(element_id, &self.cooccurrences.pairs, present, 5)
                .into_iter()
                .filter_map(|(cid, count)| peer(&cid, count))
                .collect();
        let mut switch: Vec<String> =
            isle_companions(element_id, &self.cooccurrences.pairs, present, 6)
                .into_iter()
                .map(|(cid, _)| cid)
                .collect();
        for el in &self.elements {
            if switch.len() >= 6 {
                break;
            }
            if el.home_island_id == element.home_island_id
                && el.id != element.id
                && !switch.contains(&el.id)
            {
                switch.push(el.id.clone());
            }
        }
        let relations = self
            .book
            .v3()
            .map(|v3| {
                dr_view_peek::relations_of(&self.relation_types, &self.relations, v3, element_id)
            })
            .unwrap_or_default();
        Some(Facts {
            id: element.id.clone(),
            name: element.name.clone(),
            mark: element.sand_kind,
            color: self.element_color(element),
            home: Some(cat_name),
            summary: element.summary.clone(),
            mentions: self
                .cooccurrences
                .mentions
                .get(element_id)
                .copied()
                .unwrap_or(0),
            relations,
            companions,
            switch: switch.iter().filter_map(|id| peer(id, 0)).collect(),
            card: true,
        })
    }

    /// The sheet's facts for island or nested sub-group level `island_id`.
    pub(crate) fn island_facts(&self, island_id: &str) -> Option<Facts> {
        if let Some(model) = self.island_models.iter().find(|m| m.island_id == island_id) {
            let entry_id = model.creation_level_id.clone()?;
            return Some(Facts {
                id: entry_id,
                name: model.title.clone(),
                mark: model.sand_kind,
                color: model.color.as_deref().and_then(color_of),
                home: None,
                summary: String::new(),
                mentions: 0,
                relations: Vec::new(),
                companions: Vec::new(),
                switch: Vec::new(),
                card: false,
            });
        }
        let v3 = self.book.v3()?;
        let entry = v3.entry(island_id)?;
        let app = v3.appearance(island_id);
        Some(Facts {
            id: island_id.to_owned(),
            name: entry.title.clone(),
            mark: app.as_ref().map_or(sand::Kind::Category, |a| a.sand),
            color: app
                .as_ref()
                .and_then(|a| a.color.as_deref())
                .and_then(color_of),
            home: None,
            summary: String::new(),
            mentions: 0,
            relations: Vec::new(),
            companions: Vec::new(),
            switch: Vec::new(),
            card: false,
        })
    }

    /// Hands the card what it should say now, after the islands reloaded.
    pub(crate) fn sync_peek_facts(&mut self, cx: &mut Context<Self>) {
        // A phone has the card at its foot in the sheet's place.
        if dr_ui::touch::is_phone(cx) {
            return;
        }
        let facts = match self.island_subject() {
            Some(IslandSubject::Element(id)) => self.element_facts(&id, cx),
            Some(IslandSubject::Island(id)) if self.peek.read(cx).is_open() => {
                self.island_facts(&id)
            }
            Some(IslandSubject::Island(_)) => return,
            None => None,
        };
        self.peek
            .update(cx, |peek, cx| peek.update_facts(facts, cx));
    }

    /// The islands' own small card, for an island that has no entry sheet of
    /// its own (e.g. uncategorized loose island) or when direct-sheet is off.
    pub(crate) fn render_floating_island(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let Some(IslandSubject::Island(id)) = self.island_subject() else {
            return None;
        };
        let peek = self.peek.read(cx);
        if peek.mode() == PeekMode::Sheet
            || (peek.direct_sheet() && self.island_facts(&id).is_some())
        {
            return None;
        }
        self.island_models
            .iter()
            .any(|m| m.island_id == id)
            .then(|| self.render_island_peek(&id, window, cx))
    }

    pub(crate) fn render_island_peek(
        &self,
        island_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let Some(model) = self.island_models.iter().find(|m| m.island_id == island_id) else {
            return div().into_any_element();
        };
        let color = model
            .color
            .as_deref()
            .and_then(color_of)
            .unwrap_or_else(|| p.ink(2));
        let title_str = if model.title.trim().is_empty() {
            t(cx, k_se::UNNAMED_CATEGORY)
        } else {
            SharedString::from(model.title.clone())
        };

        let mut seen = std::collections::HashSet::new();
        let mut members: Vec<(&str, &str, sand::Kind, u32)> = Vec::new();
        for g in &model.groups {
            for item in &g.items {
                if seen.insert(item.id.as_str()) {
                    let m = self
                        .cooccurrences
                        .mentions
                        .get(&item.id)
                        .copied()
                        .unwrap_or(0);
                    members.push((item.id.as_str(), item.name.as_str(), item.sand_kind, m));
                }
            }
        }
        members.sort_by(|a, b| b.3.cmp(&a.3).then_with(|| a.1.cmp(b.1)));

        let member_count = members.len();
        let meta_label = tf(cx, k_island::CATEGORY_META, &[("count", &member_count)]);

        let member_rows: Vec<AnyElement> = members
            .iter()
            .take(8)
            .map(|&(eid, ename, skind, mentions)| {
                let aside = if mentions > 0 {
                    tf(cx, k_island::MENTIONS, &[("count", &mentions)])
                } else {
                    t(cx, k_island::UNMENTIONED)
                };
                let target_id = eid.to_owned();
                let mem_mark_id = format!("se-cat-mem-mark-{eid}");
                div()
                    .id(ElementId::Name(format!("se-cat-member-{eid}").into()))
                    .w_full()
                    .px(px(6.0))
                    .py(px(3.0))
                    .rounded(px(radius::SM))
                    .cursor_pointer()
                    .hover(|s| s.bg(p.wash_hover()))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.focus_element(Some(target_id.clone()), window, cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(5.0))
                            .child(
                                KindMark::new(ElementId::Name(mem_mark_id.into()), skind)
                                    .color(color)
                                    .scale(11.0 / 14.0),
                            )
                            .child(
                                div()
                                    .type_px(s.label, s.line_caption)
                                    .text_color(p.ink(1).solid())
                                    .child(SharedString::from(ename.to_owned())),
                            ),
                    )
                    .child(
                        div()
                            .type_px(s.label, s.line_caption)
                            .text_color(p.ink(3).solid())
                            .child(aside),
                    )
                    .into_any_element()
            })
            .collect();

        let create_level_opt = model
            .creation_level_id
            .clone()
            .filter(|lid| !model.is_uncategorized && self.can_create_in(lid));
        let can_open_entry = model.creation_level_id.is_some();
        let is_island_pinned = self.pinned_islands.contains_key(island_id);
        let unpin_island_id = island_id.to_owned();

        let card = div()
            .id("se-island-category-peek")
            .absolute()
            .top(px(16.0))
            .right(px(16.0))
            .w(px(dr_view_peek::CARD_WIDTH))
            .p(px(12.0))
            .rounded(px(radius::MD))
            .border(px(surface::HAIRLINE))
            .border_color(p.hairline())
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                KindMark::new("se-cat-peek-head-mark", model.sand_kind)
                                    .color(color)
                                    .scale(13.0 / 14.0),
                            )
                            .child(
                                div()
                                    .type_px(s.secondary, s.line_caption)
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(p.ink(1).solid())
                                    .child(title_str),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .type_px(s.label, s.line_caption)
                                    .text_color(p.ink(3).solid())
                                    .child(meta_label),
                            )
                            .child(
                                Button::new("se-cat-peek-close", t(cx, k_detail::CLOSE))
                                    .text()
                                    .small()
                                    .icon(Icon::Close)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.close_island(cx);
                                    })),
                            ),
                    ),
            )
            .when(!member_rows.is_empty(), |d| {
                d.child(
                    div()
                        .pt(px(6.0))
                        .border_t(px(surface::HAIRLINE))
                        .border_color(p.hairline())
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .children(member_rows),
                )
            })
            .when(
                create_level_opt.is_some() || can_open_entry || is_island_pinned,
                |d| {
                    d.child(
                        div()
                            .pt(px(6.0))
                            .border_t(px(surface::HAIRLINE))
                            .border_color(p.hairline())
                            .flex()
                            .flex_wrap()
                            .gap(px(6.0))
                            .when(is_island_pinned, |bar| {
                                bar.child(
                                    Button::new(
                                        "se-cat-unpin-island",
                                        t(cx, dr_i18n::keys::shell_ui::UNPIN_ISLAND),
                                    )
                                    .text()
                                    .small()
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.unpin_island(&unpin_island_id, cx);
                                        },
                                    )),
                                )
                            })
                            .when_some(create_level_opt, |bar, level_id| {
                                bar.child(
                                    Button::new("se-cat-new-element", t(cx, k_isles::NEW_ELEMENT))
                                        .text()
                                        .small()
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.create_element(&level_id, window, cx);
                                        })),
                                )
                            })
                            .when(can_open_entry, |bar| {
                                bar.child(
                                    Button::new("se-cat-open-tab", t(cx, k_island::OPEN_IN_TAB))
                                        .text()
                                        .small()
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_island_in_tab(window, cx);
                                        })),
                                )
                                .child(
                                    Button::new("se-cat-edit", t(cx, k_detail::EDIT))
                                        .text()
                                        .small()
                                        .icon(Icon::Edit)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.grow_island(window, cx);
                                        })),
                                )
                            }),
                    )
                },
            );
        paper::flat_surface(p.paper, card).into_any_element()
    }
}
