//! The phone's menus: what the desktop floats beside its buttons, on the
//! card at the window's foot. The rows are the desktop's own
//! ([`Timeline::popup_rows`]) with what the head has no room for before
//! them, and the plus's.

use super::*;

impl Timeline {
    /// The open menu, on the card at the window's foot.
    pub(super) fn phone_popup(
        &self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let popup = self.popup.as_ref()?;
        let title = match &popup.of {
            MenuOf::Views => t(cx, keys::v3_timeline::VIEWS),
            MenuOf::ViewActions => self.view()?.name.clone().into(),
            MenuOf::Entries(lane) => self.book.v3()?.entry(lane)?.title.clone().into(),
            MenuOf::Pin(id) => {
                let pin = self.view()?.pins.iter().find(|pin| &pin.id == id)?;
                pin.label.clone().into()
            }
            MenuOf::Bind(_) => t(cx, keys::v3_timeline::BIND_ENTRY),
            MenuOf::NewViewMenu => t(cx, keys::v3_timeline::NEW_VIEW),
            MenuOf::NewViewFromLanes => t(cx, keys::v3_timeline::NEW_VIEW_FROM_LANES),
            MenuOf::Place => t(cx, keys::v3_timeline::PLACE_ENTRY),
            MenuOf::Layer(layer) => Self::ruler_layer_label(self.view()?, *layer, cx),
        };
        let rows = match &popup.of {
            MenuOf::Place => self.place_rows(theme, cx),
            MenuOf::Layer(layer) => self.layer_rows(*layer, cx),
            MenuOf::Views => self
                .popup_rows(&MenuOf::Views, theme, cx)?
                .child(separator(theme.palette))
                .children(self.popup_rows(&MenuOf::NewViewMenu, theme, cx)),
            MenuOf::ViewActions => self
                .more_rows(theme, cx)
                .child(separator(theme.palette))
                .children(self.popup_rows(&MenuOf::ViewActions, theme, cx)),
            of => self.popup_rows(of, theme, cx)?,
        };
        let (s, close) = (theme.scale, cx.weak_entity());
        let content = div()
            .py(px(space::S3))
            .font_role(FontRole::Ui)
            .type_px(s.menu_text, s.menu_line)
            .child(section_label(title, theme))
            .child(rows);
        let content = settled("v3-timeline-rows", content, window, cx);
        Some(touch::sheet(
            "v3-timeline-menu",
            content,
            Rc::new(move |_, cx| {
                close
                    .update(cx, |this, cx| {
                        this.popup = None;
                        cx.notify();
                    })
                    .ok();
            }),
            window,
            cx,
        ))
    }

    /// The plus: the lane an entry goes on, then a lane or a pin of its own.
    fn place_rows(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let mut menu = div().flex().flex_col().flex_none();
        let lanes = self.lanes();
        for lane in &lanes {
            let (kind, color) = mark_of(&self.book, &lane.id);
            let id = lane.id.clone();
            menu = menu.child(
                MenuItem::new(
                    SharedString::from(format!("v3-place-on-{id}")),
                    RowIcon::Mark(kind, color),
                    lane.title.clone(),
                )
                .opens()
                .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                    this.popup = Some(Popup::new(MenuOf::Entries(id.clone()), e.position()));
                    cx.notify();
                })),
            );
        }
        menu.when(!lanes.is_empty(), |menu| {
            menu.child(separator(theme.palette))
        })
        .child(
            MenuItem::new(
                "v3-place-new-lane",
                Icon::Plus,
                t(cx, keys::v3_timeline::NEW_LANE),
            )
            .disabled(self.view().is_none_or(|view| view.level.is_none()))
            .on_click(cx.listener(|this, _, _, cx| {
                this.popup = None;
                this.create_lane_entry(cx);
            })),
        )
        .child(
            MenuItem::new(
                "v3-place-new-pin",
                Icon::Plus,
                t(cx, keys::v3_timeline::NEW_PIN),
            )
            .on_click(cx.listener(|this, _, window, cx| {
                // In sight, where a card is scrolled to as well.
                let Some(sheet) = this.sheet else { return };
                let (gone, _) = this.gone_by(sheet.run);
                let (room, _) = this.sheet_room(sheet.run);
                let at = sheet.at(gone + room * 0.35).round();
                this.new_pin_on_layer(at, 0, window, cx);
            })),
        )
    }

    /// What the head has no room for.
    fn more_rows(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let placed = self.has_placed_entries();
        let mut menu = div()
            .flex()
            .flex_col()
            .flex_none()
            .child(
                MenuItem::new(
                    "v3-view-open-book",
                    Icon::OpenBook,
                    t(cx, keys::v3_shell::BOOK_VIEW),
                )
                .disabled(!placed)
                .on_click(cx.listener(|this, _, _, cx| this.open_book_view(cx))),
            )
            .child(
                MenuItem::new(
                    "v3-timeline-spread",
                    Icon::LanesStagger,
                    t(cx, keys::story_graph::SPREAD),
                )
                .disabled(!placed)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.popup = None;
                    this.spread_overlaps(cx);
                    cx.notify();
                })),
            );
        if self.run() == Run::Across {
            menu = menu.child(
                MenuItem::new(
                    "v3-timeline-minimap-toggle",
                    Icon::OvFolding,
                    t(
                        cx,
                        if self.show_minimap {
                            keys::v3_timeline::HIDE_MINIMAP
                        } else {
                            keys::v3_timeline::SHOW_MINIMAP
                        },
                    ),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.popup = None;
                    this.toggle_minimap(cx);
                })),
            );
        }
        let Some(view) = self.view() else {
            return menu;
        };
        let layers = self.ruler_layer_count(view);
        menu = menu.child(separator(theme.palette)).child(section_label(
            t(cx, keys::project_templates::TIME_PINS),
            theme,
        ));
        for layer in 0..layers {
            menu = menu.child(
                MenuItem::new(
                    SharedString::from(format!("v3-more-layer-{layer}")),
                    Icon::Layers,
                    Self::ruler_layer_label(view, layer, cx),
                )
                .opens()
                .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                    this.popup = Some(Popup::new(MenuOf::Layer(layer), e.position()));
                    cx.notify();
                })),
            );
        }
        menu.child(
            MenuItem::new(
                "v3-add-ruler-layer",
                Icon::Plus,
                t(cx, keys::v3_timeline::ADD_RULER_LAYER),
            )
            .disabled(layers >= MAX_RULER_LAYERS)
            .on_click(cx.listener(|this, _, _, cx| {
                this.popup = None;
                this.add_ruler_layer(cx);
            })),
        )
    }

    /// One layer of the pins: its name, and away with it once it is empty.
    fn layer_rows(&self, layer: usize, cx: &mut Context<Self>) -> Div {
        let empty = self.view().is_some_and(|view| {
            view.pins
                .iter()
                .all(|pin| !pin.at.is_finite() || model::pin_layer(pin) != layer)
        });
        div()
            .flex()
            .flex_col()
            .flex_none()
            .child(
                MenuItem::new(
                    "v3-ruler-layer-rename",
                    Icon::Edit,
                    t(cx, keys::v3_timeline::RENAME_RULER_LAYER),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.rename_ruler_layer(layer, window, cx);
                })),
            )
            .child(
                MenuItem::new(
                    "v3-ruler-layer-remove",
                    Icon::Minus,
                    t(cx, keys::v3_timeline::REMOVE_RULER_LAYER),
                )
                .disabled(layer == 0 || !empty)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.popup = None;
                    this.remove_ruler_layer(layer, cx);
                })),
            )
    }
}
