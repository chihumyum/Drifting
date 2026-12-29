use super::interaction::{PinDrag, PinEdit, PinEnd};
use super::*;
use dr_shell::{
    book::color_of,
    pages::{CardRows, PageMenuItem, PageMenuSection},
    workspace::FillPlace,
};
use dr_ui::{
    Theme,
    components::{
        Button, CardAction, CardBody, HoverCard, InlineEdit, Layer, Menu, MenuItem,
        PanelIconButton, RowIcon, SandCell,
        menu::{section_label, separator},
        overlay::{self, Place},
        paper,
        reorder::{glide, use_glide},
        scroll_y, tooltip,
    },
    fonts::Role as FontRole,
    glass::{self, Kind, Mode, Spec, Tone},
    sand::{self, Icon},
    style::DrStyled,
    tokens::{radius, space, surface},
};

impl Timeline {
    pub(super) fn header_minimap(
        &self,
        view: &TimelineView,
        lanes: &[model::Lane],
        lane_h: f32,
        ruler_h: f32,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.show_minimap || (lanes.is_empty() && view.pins.is_empty()) {
            return None;
        }
        let dock = theme.density.dock();
        let palette = theme.palette;
        let active_entry = self.active_entry_id(cx);
        let metrics = self.minimap_metrics(view, lanes, lane_h, ruler_h);
        let mut lane_colors = Vec::with_capacity(lanes.len());
        let mut clips = Vec::new();
        for (lane_idx, lane) in lanes.iter().enumerate() {
            let color = lane
                .color
                .as_deref()
                .and_then(color_of)
                .unwrap_or(palette.accent);
            lane_colors.push(color);
            for (i, clip) in lane.clips.iter().enumerate() {
                clips.push(minimap::MinimapClip {
                    lane_idx,
                    at: clip.at,
                    span: clip.span.unwrap_or(model::DEFAULT_SPAN),
                    next: lane.clips.get(i + 1).map(|next| next.at),
                    color,
                    active: active_entry.as_deref() == Some(clip.entry.as_str()),
                });
            }
        }
        let pins = view
            .pins
            .iter()
            .filter(|p| p.at.is_finite())
            .map(|p| minimap::MinimapPin {
                at: p.at,
                color: pin_color(p, palette),
            })
            .collect();
        let dragging = self.minimap_drag.is_some();
        let scene = minimap::MinimapScene {
            metrics,
            lane_colors,
            clips,
            pins,
            dragging,
        };
        let bounds_cell = self.minimap_bounds.clone();
        let height = (dock.head_height - 4.0).max(22.0);
        Some(
            div()
                .id("v3-timeline-minimap")
                .debug_selector(|| "v3-timeline-minimap".into())
                .w_full()
                .h(px(height))
                .rounded(px(radius::SM))
                .bg(palette.paper.solid())
                .border(px(surface::HAIRLINE))
                .border_color(if dragging {
                    palette.accent.alpha(0.55)
                } else {
                    palette.hairline()
                })
                .hover(|st| st.border_color(palette.ink(3).alpha(0.32)))
                .when(dragging, |el| el.cursor_grabbing())
                .when(!dragging, |el| el.cursor_grab())
                .role(gpui::Role::Group)
                .aria_label(t(cx, keys::v3_timeline::MINIMAP))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, e: &MouseDownEvent, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        this.minimap_mouse_down(e.position, cx);
                    }),
                )
                .child(
                    canvas(
                        move |b, _, _| bounds_cell.set(Some(b)),
                        move |b, _, window, _| {
                            minimap::paint_minimap(b, &scene, palette, window);
                        },
                    )
                    .size_full(),
                )
                .into_any_element(),
        )
    }

    fn header(
        &self,
        lanes: &[model::Lane],
        lane_h: f32,
        ruler_h: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let dock = theme.density.dock();
        let mut row = div()
            .id("v3-timeline-header")
            .debug_selector(|| "v3-timeline-header".into())
            .h(px(dock.head_height))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(dock.gap))
            .px(px(dock.pad_x))
            .py(px(space::S0))
            .bg(theme.palette.desk.solid());
        if let Some(edit) = self
            .editing
            .as_ref()
            .filter(|e| matches!(e.kind, EditKind::View { .. }))
        {
            row = row.child(
                div()
                    .id("v3-timeline-editor")
                    .debug_selector(|| "v3-timeline-editor".into())
                    .w(px(220.))
                    .role(gpui::Role::Group)
                    .aria_label(edit.field.read(cx).text())
                    .child(edit.field.clone()),
            );
        } else {
            let name = self
                .view()
                .map(|v| v.name.clone())
                .unwrap_or_else(|| t(cx, keys::v3_timeline::VIEWS).to_string());
            row = row.child(
                div()
                    .id("v3-timeline-views")
                    .debug_selector(|| "v3-timeline-views".into())
                    .role(gpui::Role::Button)
                    .aria_label(name.clone())
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(px(space::S1))
                    .child(name)
                    .child(sand::icon(
                        Icon::ChevronDown,
                        12.,
                        theme.palette.ink(3).solid(),
                    ))
                    .on_click(cx.listener(|this, e: &ClickEvent, _, cx| {
                        this.popup = Some(Popup::new(MenuOf::Views, e.position()));
                        cx.notify();
                    })),
            );
        }
        let filled = self
            .ws
            .upgrade()
            .is_some_and(|ws| ws.read(cx).is_filled(FillPlace::Bottom));
        let workspace = self.ws.clone();
        let has_view = self.view().is_some();
        let has_minimap_content = self
            .view()
            .is_some_and(|v| !lanes.is_empty() || !v.pins.is_empty());
        let has_placed = self.has_placed_entries();
        let has_active_placed = self.active_entry_id(cx).is_some();
        let minimap = self
            .view()
            .and_then(|v| self.header_minimap(v, lanes, lane_h, ruler_h, &theme, cx));
        row.when(has_view, |el| {
            el.child(
                div()
                    .debug_selector(|| "v3-timeline-view-actions".into())
                    .child(
                        PanelIconButton::new("v3-timeline-view-actions", Icon::More)
                            .label(t(cx, keys::v3_timeline::VIEW_ACTIONS))
                            .on_click(cx.listener(|this, e: &ClickEvent, _, cx| {
                                this.popup = Some(Popup::new(MenuOf::ViewActions, e.position()));
                                cx.notify();
                            })),
                    ),
            )
        })
        .child(
            div().debug_selector(|| "v3-timeline-new".into()).child(
                PanelIconButton::new("v3-timeline-new", Icon::Plus)
                    .label(t(cx, keys::v3_timeline::NEW_VIEW))
                    .on_click(cx.listener(|this, e: &ClickEvent, _, cx| {
                        this.popup = Some(Popup::new(MenuOf::NewViewMenu, e.position()));
                        cx.notify();
                    })),
            ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .items_center()
                .px(px(space::S1))
                .children(minimap),
        )
        .when(has_view, |el| {
            let minimap_active = has_minimap_content && self.show_minimap;
            let mut minimap_toggle =
                PanelIconButton::new("v3-timeline-minimap-toggle", Icon::OvFolding)
                    .label(t(
                        cx,
                        if self.show_minimap {
                            keys::v3_timeline::HIDE_MINIMAP
                        } else {
                            keys::v3_timeline::SHOW_MINIMAP
                        },
                    ))
                    .disabled(!has_minimap_content)
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_minimap(cx)));
            if minimap_active {
                minimap_toggle = minimap_toggle.accent();
            }
            let book_view_label = t(cx, keys::v3_shell::BOOK_VIEW);
            let book_view_tip = if has_placed {
                book_view_label.clone()
            } else {
                t(cx, keys::v3_timeline::EMPTY_BOOK_VIEW)
            };
            el.child(
                div()
                    .debug_selector(|| "v3-timeline-minimap-toggle".into())
                    .flex_none()
                    .child(minimap_toggle),
            )
            .child(
                div()
                    .debug_selector(|| "v3-view-open-book".into())
                    .flex_none()
                    .child(
                        PanelIconButton::new("v3-view-open-book", Icon::OpenBook)
                            .label(book_view_label)
                            .tooltip(book_view_tip)
                            .disabled(!has_placed)
                            .on_click(cx.listener(|this, _, _, cx| this.open_book_view(cx))),
                    ),
            )
            .child(
                PanelIconButton::new("v3-timeline-locate", Icon::Locate)
                    .label(t(cx, keys::v3_timeline::LOCATE_CURRENT))
                    .disabled(!has_active_placed)
                    .on_click(cx.listener(|this, _, _, cx| this.locate_current_entry(cx))),
            )
        })
        .child(
            PanelIconButton::new(
                "v3-timeline-fill",
                if filled {
                    Icon::WindowRestore
                } else {
                    Icon::Fullscreen
                },
            )
            .label(t(
                cx,
                if filled {
                    keys::v5_fill::EXIT_FILL
                } else {
                    keys::v5_fill::FILL
                },
            ))
            .on_click(move |_, window, cx| {
                let _ =
                    workspace.update(cx, |ws, cx| ws.toggle_fill(FillPlace::Bottom, window, cx));
            }),
        )
        .into_any_element()
    }

    /// The rows of the menu that is open.
    pub(super) fn popup_rows(
        &self,
        of: &MenuOf,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let book = self.book.v3()?;
        let mut menu = div().flex().flex_col().flex_none();
        match of {
            MenuOf::Place | MenuOf::Layer(_) => return None,
            MenuOf::Views => {
                for v in book
                    .timeline_views
                    .iter()
                    .filter(|v| v.deleted_at.is_none())
                {
                    let id = v.id.clone();
                    menu = menu.child(
                        MenuItem::new(
                            SharedString::from(format!("v3-view-{}", v.id)),
                            Icon::Bamboo,
                            v.name.clone(),
                        )
                        .checked(self.view().is_some_and(|selected| selected.id == v.id))
                        .on_click(cx.listener(move |this, _, _, cx| this.select(id.clone(), cx))),
                    );
                }
            }
            MenuOf::NewViewMenu => {
                menu = menu
                    .child(
                        MenuItem::new(
                            "v3-new-blank-view",
                            Icon::Plus,
                            t(cx, keys::v3_timeline::NEW_BLANK_VIEW),
                        )
                        .on_click(cx.listener(|this, _, window, cx| this.rename(true, window, cx))),
                    )
                    .child(
                        MenuItem::new(
                            "v3-new-view-from-lanes",
                            Icon::Branch,
                            t(cx, keys::v3_timeline::NEW_VIEW_FROM_LANES),
                        )
                        .opens()
                        .on_click(cx.listener(
                            |this, e: &ClickEvent, _, cx| {
                                this.popup =
                                    Some(Popup::new(MenuOf::NewViewFromLanes, e.position()));
                                cx.notify();
                            },
                        )),
                    );
            }
            MenuOf::ViewActions => {
                let hidden_count = self.hidden_lane_count();
                menu = menu
                    .child(
                        MenuItem::new(
                            "v3-view-rename",
                            Icon::Edit,
                            t(cx, keys::v3_timeline::RENAME_VIEW),
                        )
                        .disabled(self.view().is_none())
                        .on_click(
                            cx.listener(|this, _, window, cx| this.rename(false, window, cx)),
                        ),
                    )
                    .child(
                        MenuItem::new(
                            "v3-view-new-from-lanes",
                            Icon::Branch,
                            t(cx, keys::v3_timeline::NEW_VIEW_FROM_LANES),
                        )
                        .opens()
                        .on_click(cx.listener(
                            |this, e: &ClickEvent, _, cx| {
                                this.popup =
                                    Some(Popup::new(MenuOf::NewViewFromLanes, e.position()));
                                cx.notify();
                            },
                        )),
                    )
                    .when(hidden_count > 0, |menu| {
                        menu.child(
                            MenuItem::new(
                                "v3-view-restore-hidden-lanes",
                                Icon::Rotate,
                                dr_shell::strings::tf(
                                    cx,
                                    keys::v3_timeline::RESTORE_HIDDEN_LANES,
                                    &[("count", &hidden_count)],
                                ),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.restore_hidden_lanes(cx);
                            })),
                        )
                    })
                    .child(
                        MenuItem::new(
                            "v3-view-delete",
                            Icon::Trash,
                            t(cx, keys::v3_timeline::DELETE_VIEW),
                        )
                        .danger()
                        .disabled(self.view().is_none())
                        .on_click(cx.listener(|this, _, _, cx| this.delete_view(cx))),
                    );
            }
            MenuOf::Entries(lane) | MenuOf::Bind(lane) => {
                let bind = matches!(of, MenuOf::Bind(_));
                if !bind {
                    let target = lane.clone();
                    menu = menu.child(
                        MenuItem::new(
                            "v3-lane-new-entry",
                            Icon::Plus,
                            t(cx, keys::v3_timeline::NEW_ENTRY_IN_LANE),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.create_entry_in_lane(target.clone(), cx);
                        })),
                    );
                }
                for e in book.entries.iter().filter(|e| e.deleted_at.is_none()) {
                    // Any entry can join a lane that accepts members.
                    if !bind && (&e.id == lane || !book.accepts_members(lane)) {
                        continue;
                    }
                    let id = e.id.clone();
                    let target = lane.clone();
                    let drag = self
                        .page_host()
                        .map(|page| EntryDrag::new(page, id.clone(), e.title.clone()));
                    let appearance = book.appearance(&id).expect("live entry appearance");
                    let mark = sand::KindMark::new(
                        SharedString::from(format!("v3-entry-pick-mark-{id}")),
                        appearance.sand,
                    )
                    .when_some(
                        appearance.color.as_deref().and_then(color_of),
                        |mark, color| mark.color(color),
                    );
                    let picker = SharedString::from(format!("v3-entry-picker-{id}"));
                    let row = div()
                        .id(picker.clone())
                        .debug_selector(move || picker.to_string())
                        .role(gpui::Role::Button)
                        .aria_label(e.title.clone())
                        .cursor_grab()
                        .px(px(space::S5))
                        .py(px(space::S1))
                        .when(theme.touch(), |row| row.min_h(px(theme.scale.menu_row)))
                        .flex()
                        .items_center()
                        .gap(px(space::S3))
                        .child(mark)
                        .child(e.title.clone())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if bind {
                                this.edit_pin(target.clone(), PinEdit::Bind(Some(id.clone())), cx);
                            } else {
                                this.place_picked(id.clone(), target.clone(), cx);
                            }
                        }))
                        .when_some(drag, |row, drag| {
                            row.on_drag(drag, {
                                let entity = cx.entity();
                                move |drag: &EntryDrag, offset, _, cx| {
                                    drag.set_grab(f32::from(offset.x));
                                    entity.update(cx, |this, cx| {
                                        this.popup = None;
                                        cx.notify();
                                    });
                                    cx.new(|_| Ghost {
                                        title: drag.title.clone(),
                                        hide_over: None,
                                    })
                                }
                            })
                        });
                    menu = menu.child(row);
                }
            }
            MenuOf::Pin(id) => {
                let pin_id = id.clone();
                menu = menu.child(
                    MenuItem::new(
                        "v3-pin-rename",
                        Icon::Edit,
                        t(cx, keys::v3_timeline::RENAME_PIN),
                    )
                    .on_click(
                        cx.listener(move |this, _, w, cx| this.rename_pin(pin_id.clone(), w, cx)),
                    ),
                );
                let pin_id = id.clone();
                menu = menu.child(
                    MenuItem::new(
                        "v3-pin-bind",
                        Icon::KnotLinks,
                        t(cx, keys::v3_timeline::BIND_ENTRY),
                    )
                    .on_click(cx.listener(
                        move |this, e: &ClickEvent, _, cx| {
                            this.popup =
                                Some(Popup::new(MenuOf::Bind(pin_id.clone()), e.position()));
                            cx.notify();
                        },
                    )),
                );
                if let Some(pin) = self
                    .view()
                    .and_then(|v| v.pins.iter().find(|p| &p.id == id))
                    && let Some(entry) = &pin.entry
                {
                    let entry = entry.clone();
                    menu = menu.child(
                        MenuItem::new("v3-pin-open", Icon::ArrowIn, t(cx, keys::v3_shell::OPEN))
                            .on_click(cx.listener(move |this, e, _, cx| this.open(&entry, e, cx))),
                    );
                    let pin_id = id.clone();
                    menu = menu.child(
                        MenuItem::new(
                            "v3-pin-detach",
                            Icon::Minus,
                            t(cx, keys::v3_timeline::DETACH_ENTRY),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.edit_pin(pin_id.clone(), PinEdit::Bind(None), cx)
                        })),
                    );
                }
                menu = menu
                    .child(separator(theme.palette))
                    .child(section_label(t(cx, keys::v3_timeline::PIN_COLOR), theme));
                let mut colors = div()
                    .flex()
                    .gap(px(space::S1))
                    .px(px(space::S5))
                    .py(px(space::S3));
                for hex in ["#b46a62", "#738f9a", "#9a8567", "#8b9472", "#8b7f9b"] {
                    let pin_id = id.clone();
                    colors = colors.child(
                        div()
                            .id(SharedString::from(format!("v3-pin-color-{hex}")))
                            .size(px(24.))
                            .rounded_full()
                            .bg(color_of(hex).unwrap().solid())
                            .role(gpui::Role::Button)
                            .aria_label(hex)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.edit_pin(pin_id.clone(), PinEdit::Color(Some(hex.into())), cx)
                            })),
                    );
                }
                menu = menu.child(colors);
                let pin_id = id.clone();
                menu = menu.child(
                    MenuItem::new(
                        "v3-pin-custom-color",
                        Icon::Enso,
                        t(cx, keys::common::CUSTOM_COLOR),
                    )
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.custom_pin_color(pin_id.clone(), w, cx)
                    })),
                );
                let pin_id = id.clone();
                menu = menu.child(
                    MenuItem::new("v3-pin-delete", Icon::Trash, t(cx, keys::common::DELETE))
                        .danger()
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.delete_pin(pin_id.clone(), cx)),
                        ),
                );
            }
            MenuOf::NewViewFromLanes => {
                for e in book.entries.iter().filter(|e| e.deleted_at.is_none()) {
                    if !e.level {
                        continue;
                    }
                    let id = e.id.clone();
                    let icon: RowIcon = match book.appearance(&id) {
                        Some(appearance) => RowIcon::Mark(
                            appearance.sand,
                            appearance.color.as_deref().and_then(color_of),
                        ),
                        None => Icon::Branch.into(),
                    };
                    menu = menu.child(
                        MenuItem::new(
                            SharedString::from(format!("v3-new-view-level-{id}")),
                            icon,
                            e.title.clone(),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.create_view_from_level(id.clone(), cx);
                        })),
                    );
                }
            }
        }
        Some(menu)
    }

    fn popup(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let popup = self.popup.as_ref()?;
        let theme = Theme::of(window, cx);
        let menu = self.popup_rows(&popup.of, &theme, cx)?;
        let label = t(
            cx,
            match &popup.of {
                MenuOf::Views => keys::v3_timeline::VIEWS,
                MenuOf::NewViewMenu => keys::v3_timeline::NEW_VIEW,
                MenuOf::ViewActions => keys::v3_timeline::VIEW_ACTIONS,
                MenuOf::Bind(_) => keys::v3_timeline::BIND_ENTRY,
                MenuOf::NewViewFromLanes => keys::v3_timeline::NEW_VIEW_FROM_LANES,
                _ => keys::v3_timeline::PLACE_ENTRY,
            },
        );
        let scroll = scroll_y("v3-timeline-popup-scroll")
            .role(gpui::Role::Group)
            .aria_label(label)
            .max_h(px(360.))
            .track_scroll(&popup.scroll)
            .child(menu);
        let close = cx.listener(|this, _: &(), _, cx| {
            this.popup = None;
            cx.notify();
        });
        let escape = overlay::escape("v3-timeline-menu-esc", window, cx, close);
        Some(
            overlay::float(
                Place::Point(popup.at),
                Layer::Popover,
                div()
                    .child(escape)
                    .child(Menu::new("v3-timeline-menu").child(scroll))
                    .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                        this.popup = None;
                        cx.notify();
                    })),
            )
            .into_any_element(),
        )
    }

    /// The one row of the lane-name column with a plus at its start, under
    /// the last lane (2026-12-03): it makes an entry in the level the view
    /// binds, so a new lane appears here and in the left column
    /// (2026-12-04 作者定：视图绑一个层级).
    fn plus_row(&self, cx: &mut Context<Self>) -> Div {
        let id = "v3-add-lane";
        div()
            .h(px(model::PLUS_ROW))
            .flex_none()
            .flex()
            .items_center()
            // The plus's own icon lines up with the lanes' marks.
            .pl(px(space::S2))
            .child(
                div().debug_selector(move || id.into()).child(
                    PanelIconButton::new(id, Icon::Plus)
                        .label(t(cx, keys::v3_timeline::NEW_LANE))
                        .disabled(self.view().is_none_or(|v| v.level.is_none()))
                        .on_click(cx.listener(|this, _, _, cx| this.create_lane_entry(cx))),
                ),
            )
    }

    #[doc(hidden)]
    pub fn lane_card_rows(&self, lane_id: &str, cx: &Context<Self>) -> CardRows {
        let lanes = self.lanes();
        let Some(index) = lanes.iter().position(|l| l.id == lane_id) else {
            return CardRows::default();
        };
        self.lane_card_rows_at(
            &cx.weak_entity(),
            lane_id,
            index > 0,
            index + 1 < lanes.len(),
            self.shown_view(),
            cx,
        )
    }

    pub(super) fn lane_card_rows_at(
        &self,
        weak: &WeakEntity<Self>,
        lane_id: &str,
        can_up: bool,
        can_down: bool,
        shown: Option<write::ShownView>,
        cx: &App,
    ) -> CardRows {
        let is_level = self
            .book
            .v3()
            .and_then(|b| b.entry(lane_id))
            .is_some_and(|e| e.level);
        let mut lead = Vec::new();
        if !is_level {
            let (book_weak, book_id) = (weak.clone(), lane_id.to_owned());
            lead.push(PageMenuItem {
                id: SharedString::from(format!("v3-lane-hc-book-{lane_id}")),
                icon: Icon::OpenBook.into(),
                label: t(cx, keys::v3_shell::BOOK_VIEW),
                checked: false,
                danger: false,
                run: Rc::new(move |_, cx| {
                    let _ = book_weak.update(cx, |this, cx| {
                        this.open_lane_book_view(book_id.clone(), cx);
                    });
                }),
            });
        }
        // What goes on the lane is hung on it, a new entry or one picked
        // (DV, 2026-11-16).
        let (entries_weak, entries_id) = (weak.clone(), lane_id.to_owned());
        lead.push(PageMenuItem {
            id: SharedString::from(format!("v3-lane-hc-entries-{lane_id}")),
            icon: Icon::Plus.into(),
            label: t(cx, keys::v3_timeline::NEW_ENTRY_IN_LANE),
            checked: false,
            danger: false,
            run: Rc::new(move |window, cx| {
                let at = window.mouse_position();
                let _ = entries_weak.update(cx, |this, cx| {
                    this.popup = Some(Popup::new(MenuOf::Entries(entries_id.clone()), at));
                    cx.notify();
                });
            }),
        });
        for (dir, can, icon, label) in [
            (-1, can_up, Icon::ChevronUp, keys::v3_timeline::MOVE_UP),
            (1, can_down, Icon::ChevronDown, keys::v3_timeline::MOVE_DOWN),
        ] {
            if !can {
                continue;
            }
            let suffix = if dir < 0 { "up" } else { "down" };
            let (w, lane_id_owned, shown) = (weak.clone(), lane_id.to_owned(), shown.clone());
            lead.push(PageMenuItem {
                id: SharedString::from(format!("v3-lane-hc-{suffix}-{lane_id}")),
                icon: icon.into(),
                label: t(cx, label),
                checked: false,
                danger: false,
                run: Rc::new(move |_, cx| {
                    if let Some(scope) = shown.as_ref().and_then(write::ShownView::scope) {
                        let _ = w.update(cx, |this, cx| {
                            this.edit_view_at(
                                scope,
                                write::ViewEdit::Reorder(lane_id_owned.clone(), dir),
                                cx,
                            );
                        });
                    }
                }),
            });
        }
        let mut before_danger = Vec::new();
        if let Some(shown) = shown {
            let (w, lane_id_owned) = (weak.clone(), lane_id.to_owned());
            before_danger.push(PageMenuSection {
                title: None,
                items: vec![PageMenuItem {
                    id: SharedString::from(format!("v3-lane-hc-remove-{lane_id}")),
                    icon: Icon::Minus.into(),
                    label: t(cx, keys::v3_timeline::REMOVE_LANE),
                    checked: false,
                    danger: false,
                    run: Rc::new(move |_, cx| {
                        let Some(scope) = shown.scope() else {
                            return;
                        };
                        let _ = w.update(cx, |this, cx| {
                            this.edit_view_at(
                                scope,
                                write::ViewEdit::SetLaneHidden(lane_id_owned.clone(), true),
                                cx,
                            );
                        });
                    }),
                }],
            });
        }
        CardRows {
            lead: vec![PageMenuSection {
                title: None,
                items: lead,
            }],
            before_danger,
        }
    }

    pub(super) fn can_edit_placement(&self, lane_id: &str, entry_id: &str) -> bool {
        !self.pending.contains_key(entry_id)
            && !self.is_displaced(entry_id)
            && self.book.v3().is_some_and(|b| {
                b.memberships
                    .iter()
                    .any(|m| m.host == lane_id && m.member == entry_id)
            })
    }

    #[doc(hidden)]
    pub fn clip_card_rows(&self, lane_id: &str, entry_id: &str, cx: &Context<Self>) -> CardRows {
        self.clip_card_rows_for(
            &cx.weak_entity(),
            lane_id,
            entry_id,
            self.can_edit_placement(lane_id, entry_id),
            cx,
        )
    }

    pub(super) fn clip_card_rows_for(
        &self,
        weak: &WeakEntity<Self>,
        lane_id: &str,
        entry_id: &str,
        can_edit_placement: bool,
        cx: &App,
    ) -> CardRows {
        if !can_edit_placement {
            return CardRows::default();
        }
        let (w_rm, eid, lid) = (weak.clone(), entry_id.to_owned(), lane_id.to_owned());
        CardRows {
            lead: Vec::new(),
            before_danger: vec![PageMenuSection {
                title: None,
                items: vec![PageMenuItem {
                    id: SharedString::from(format!("v3-clip-hc-rm-{entry_id}")),
                    icon: Icon::Minus.into(),
                    label: t(cx, keys::v3_timeline::REMOVE_ENTRY),
                    checked: false,
                    danger: false,
                    run: Rc::new(move |_, cx| {
                        let _ = w_rm.update(cx, |this, cx| {
                            this.remove_entry(eid.clone(), lid.clone(), cx);
                        });
                    }),
                }],
            }],
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn rails(
        &self,
        view: &TimelineView,
        lanes: &[model::Lane],
        lane_h: f32,
        ruler_h: f32,
        layer_count: usize,
        layer_pin_counts: &[usize],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let palette = theme.palette;
        let mut ruler_rail = div()
            .h(px(ruler_h))
            .flex_none()
            .relative()
            .flex()
            .flex_col()
            .py(px(model::RULER_PAD))
            .gap(px(model::RULER_GAP));
        for layer in 0..layer_count {
            let rail_sel = format!("v3-ruler-layer-rail-{layer}");
            let rail_group = SharedString::from(rail_sel.clone());
            let is_empty = layer_pin_counts.get(layer).copied().unwrap_or(0) == 0;
            let mut layer_row = div()
                .id(SharedString::from(rail_sel.clone()))
                .debug_selector(move || rail_sel.clone())
                .h(px(model::PIN_ROW))
                .flex_none()
                .flex()
                .items_center()
                .pl(px(space::S2))
                .pr(px(space::S1))
                .gap(px(space::S1))
                .group(rail_group.clone());
            if layer == 0 {
                layer_row = layer_row.child(
                    div().debug_selector(|| "v3-add-ruler-layer".into()).child(
                        PanelIconButton::new("v3-add-ruler-layer", Icon::Plus)
                            .label(t(cx, keys::v3_timeline::ADD_RULER_LAYER))
                            .disabled(self.view().is_none())
                            .on_click(cx.listener(|this, _, _, cx| this.add_ruler_layer(cx))),
                    ),
                );
            } else if is_empty {
                let rm_sel = format!("v3-remove-ruler-layer-{layer}");
                let rm_id = SharedString::from(rm_sel.clone());
                layer_row = layer_row.child(
                    div()
                        .debug_selector(move || rm_sel.clone())
                        .opacity(0.0)
                        .group_hover(rail_group, |s| s.opacity(1.0))
                        .child(
                            PanelIconButton::new(rm_id, Icon::Minus)
                                .label(t(cx, keys::v3_timeline::REMOVE_RULER_LAYER))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.remove_ruler_layer(layer, cx);
                                })),
                        ),
                );
            } else {
                layer_row = layer_row.child(div().size(px(24.0)).flex_none());
            }
            if let Some(edit) = self
                .editing
                .as_ref()
                .filter(|e| matches!(e.kind, EditKind::RulerLayer(l) if l == layer))
            {
                layer_row = layer_row.child(
                    div()
                        .id("v3-timeline-editor")
                        .debug_selector(|| "v3-timeline-editor".into())
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .role(gpui::Role::Group)
                        .aria_label(edit.field.read(cx).text())
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(edit.field.clone()),
                );
            } else {
                let label = Self::ruler_layer_label(view, layer, cx);
                let label_sel = format!("v3-ruler-layer-label-{layer}");
                let label_id = SharedString::from(label_sel.clone());
                let rename_tip = t(cx, keys::v3_timeline::RENAME_RULER_LAYER);
                let custom_named = view
                    .layer_names
                    .get(&(layer as u32))
                    .is_some_and(|s| !s.trim().is_empty());
                layer_row = layer_row.child(
                    div()
                        .id(label_id)
                        .debug_selector(move || label_sel.clone())
                        .flex_1()
                        .min_w_0()
                        .px(px(space::S1))
                        .py(px(space::S0))
                        .rounded(px(radius::SM))
                        .cursor_pointer()
                        .role(gpui::Role::Button)
                        .aria_label(label.clone())
                        .type_px(
                            theme.scale.label.min(13.0),
                            theme.scale.line_caption.min(16.0),
                        )
                        .text_color(if custom_named {
                            palette.ink(2).solid()
                        } else {
                            palette.ink(3).solid()
                        })
                        .hover(move |s| {
                            s.bg(palette.wash_hover())
                                .text_color(palette.ink(1).solid())
                        })
                        .tooltip(tooltip(rename_tip))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.rename_ruler_layer(layer, window, cx);
                        }))
                        .child(div().min_w_0().truncate().child(label)),
                );
            }
            ruler_rail = ruler_rail.child(layer_row);
        }
        ruler_rail = ruler_rail.child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .h(px(surface::HAIRLINE))
                .bg(palette.hairline()),
        );
        // Nothing is dropped on the name column any more: the lanes are
        // what lives in the level the view binds, and an entry joins them
        // by moving there in the left column (2026-12-04 作者定).
        let rail = div()
            .id("v3-lane-rail")
            .debug_selector(|| "v3-lane-rail".into())
            .w(px(self.rail_width()))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .on_pinch(cx.listener(|this, e, w, cx| this.pinch(e, w, cx)))
            .child(ruler_rail);
        let mut rail_rows = div()
            .id("v3-lane-rail-scroll")
            // Named for the accessibility tree: a lane's name is pointed at
            // inside it (its hover card), apart from the same entry's row
            // in the left column.
            .role(gpui::Role::Group)
            .aria_label(t(cx, keys::v3_timeline::LANE_NAMES))
            .flex_1()
            .min_h_0()
            // Scrolled with the lanes by the panel's wheel (`Timeline::wheel`).
            .overflow_y_hidden()
            .track_scroll(&self.rail_scroll)
            .flex()
            .flex_col();
        let shown = self.shown_view();
        for (i, lane) in lanes.iter().enumerate() {
            let id = lane.id.clone();
            let color = lane.color.as_deref().and_then(color_of);
            let count =
                dr_shell::strings::tf(cx, keys::v3_timeline::MEMBERS, &[("count", &lane.members)]);
            let mark = self
                .book
                .v3()
                .and_then(|b| b.appearance(&lane.id))
                .map_or(sand::Kind::Storyline, |a| a.sand);
            // `W9Bottom` draws the column as the lane's mark and name only
            // (the count only once filled); what can be done to the lane is
            // on its hover card, beside the name (2026-12-03).
            let lane_cell = SandCell::new(
                SharedString::from(format!("v3-lane-name-{id}")),
                lane.title.clone(),
            )
            .mark(mark)
            .color_opt(color)
            .on_click(cx.listener({
                let id = id.clone();
                move |this, e, _, cx| this.open(&id, e, cx)
            }));
            let lane_cell_hover = match (
                self.ws.upgrade(),
                id.parse().ok().map(|entry_id| Target::Entry {
                    id: entry_id,
                    module: None,
                }),
            ) {
                (Some(ws), Some(target)) => dr_shell::workspace::page_hover_card_beside(
                    SharedString::from(format!("v3-lane-hc-{id}")),
                    lane_cell,
                    &target,
                    &ws,
                    self.lane_card_rows_at(
                        &cx.weak_entity(),
                        &id,
                        i > 0,
                        i + 1 < lanes.len(),
                        shown.clone(),
                        cx,
                    ),
                    cx,
                ),
                _ => lane_cell.into_any_element(),
            };
            // Its lower edge is pulled to make the lanes taller or shorter,
            // as the column's right edge widens it.
            let edge_selector = format!("v3-lane-edge-{id}");
            let lane_edge = div()
                .id(SharedString::from(edge_selector.clone()))
                .debug_selector(move || edge_selector)
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .h(px(5.0))
                .cursor_row_resize()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.start_lane_resize(e.position.y, i, cx);
                    }),
                );
            let row_selector = format!("v3-lane-row-{id}");
            let row = div()
                .id(SharedString::from(row_selector.clone()))
                .debug_selector(move || row_selector)
                .relative()
                .h(px(lane_h))
                .flex_none()
                .flex()
                .items_center()
                .child(div().flex_1().min_w_0().child(lane_cell_hover))
                .when(self.fill_t > 0.0, |row| {
                    row.child(
                        div()
                            .id(SharedString::from(format!("v3-lane-count-{}", lane.id)))
                            .flex_none()
                            // Clear of the track's edge (it stood against it).
                            .pr(px(space::S3))
                            .type_px(theme.scale.caption, theme.scale.line_caption)
                            .opacity(self.fill_t)
                            .role(gpui::Role::Label)
                            .aria_label(count)
                            .child(lane.members.to_string()),
                    )
                })
                .child(lane_edge);
            rail_rows = rail_rows.child(row);
        }
        // The plus heads the room under the last lane, as tall as what the
        // tracks leave there.
        rail_rows = rail_rows.child(
            self.plus_row(cx)
                .h_auto()
                .flex_1()
                .min_h(px(lane_h.max(model::PLUS_ROW)))
                .items_start()
                .pt(px(space::S0)),
        );
        // Its right edge widens and narrows it, as the side columns' inner
        // edges do (2026-12-06, the author: 「底栏lane开头的lane Label应该也
        // 允许左右调宽度。」).
        let edge = div()
            .id("v3-lane-rail-edge")
            .debug_selector(|| "v3-lane-rail-edge".into())
            .absolute()
            .top_0()
            .bottom_0()
            .right(px(-3.0))
            .w(px(6.0))
            .cursor_col_resize()
            .role(gpui::Role::Slider)
            .aria_label(t(cx, keys::v3_timeline::LANE_NAMES))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.start_rail_resize(e.position.x, cx);
                }),
            );
        rail.relative()
            .child(rail_rows)
            .child(edge)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn tracks(
        &self,
        view: &TimelineView,
        lanes: &[model::Lane],
        lane_h: f32,
        ruler_h: f32,
        layer_count: usize,
        pin_rows: &std::collections::BTreeMap<String, usize>,
        arranged: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let palette = theme.palette;
        let (min, max) = model::extent(view);
        let unit = self.scale().unit();
        let left = -f32::from(self.scroll.offset().x);
        let visible = self.bounds.get().map_or(1200., |b| f32::from(b.size.width));
        // The paper reaches past the panel's right edge however wide it is
        // dragged, and a screen past the last card (2026-12-03).
        let width = model::paper_width(
            (max - min) as f32 * unit,
            (visible - self.rail_width()).max(0.0),
        );
        let mut ruler = div()
            .id("v3-time-ruler")
            .debug_selector(|| "v3-time-ruler".into())
            .h(px(ruler_h))
            .flex_none()
            .relative()
            .flex()
            .flex_col()
            .py(px(model::RULER_PAD))
            .gap(px(model::RULER_GAP))
            .role(gpui::Role::Group)
            .aria_label(t(cx, keys::v3_timeline::RULER))
            .child(
                div()
                    .debug_selector(|| "v3-ruler-axis".into())
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(surface::HAIRLINE))
                    .bg(palette.hairline()),
            );
        if let Some(guide_x) = self.pin_drag_x {
            ruler = ruler.child(
                div()
                    .absolute()
                    .left(px(guide_x))
                    .top_0()
                    .bottom_0()
                    .w(px(1.5))
                    .bg(palette.accent.solid()),
            );
        }
        let mut row_starts: std::collections::BTreeMap<usize, Vec<f64>> =
            std::collections::BTreeMap::new();
        let mut pins_by_layer: Vec<Vec<&dr_workspace::commands::v3::types::TimelinePin>> =
            vec![Vec::new(); layer_count];
        for pin in &view.pins {
            if !pin.at.is_finite() {
                continue;
            }
            let row = pin_rows.get(&pin.id).copied().unwrap_or(0);
            row_starts.entry(row).or_default().push(pin.at);
            if let Some(slot) = pins_by_layer.get_mut(row) {
                slot.push(pin);
            }
            let x = (pin.at - min) as f32 * unit;
            if x >= left && x <= left + visible {
                let pin_color = pin_color(pin, palette);
                let stem_top = model::ruler_layer_top(row) + PIN_PILL_TOP + PIN_PILL_H;
                ruler = ruler.child(
                    div()
                        .absolute()
                        .left(px(x))
                        .top(px(stem_top))
                        .bottom_0()
                        .w(px(1.0))
                        .bg(pin_color.alpha(PIN_GUIDE_ALPHA)),
                );
            }
        }
        for starts in row_starts.values_mut() {
            starts.sort_by(f64::total_cmp);
        }
        self.pin_bounds.borrow_mut().clear();
        let editing_pin_id = self
            .editing
            .as_ref()
            .filter(|e| matches!(e.kind, EditKind::PinLabel | EditKind::PinColor))
            .map(|e| e.id.clone());
        let mut rendered_pin_editor = false;
        let fallback_layer = self
            .editing
            .as_ref()
            .filter(|e| matches!(e.kind, EditKind::PinLabel | EditKind::PinColor))
            .map(|e| e.fallback_layer.min(layer_count.saturating_sub(1)));
        for (layer, layer_pins) in pins_by_layer.into_iter().enumerate() {
            let layer_sel = format!("v3-ruler-layer-{layer}");
            let layer_label = Self::ruler_layer_label(view, layer, cx);
            let book_id_drop = self.book.id.clone();
            let view_id_drop = view.id.clone();
            let mut band = div()
                .id(SharedString::from(layer_sel.clone()))
                .debug_selector(move || layer_sel.clone())
                .h(px(model::PIN_ROW))
                .w_full()
                .flex_none()
                .relative()
                .rounded(px(radius::SM))
                .border(px(surface::HAIRLINE))
                .border_color(palette.subtle_hairline())
                .bg(palette.paper.alpha(0.5))
                .hover(move |s| s.bg(palette.paper.solid()).border_color(palette.hairline()))
                .drag_over::<PinDrag>(move |s, _, _, _| {
                    s.bg(palette.paper.solid())
                        .border_color(palette.accent.alpha(0.55))
                })
                .role(gpui::Role::Group)
                .aria_label(layer_label)
                .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                    this.point_at_ruler(layer, e, cx);
                }))
                .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                    if !over {
                        this.left_ruler(layer, cx);
                    }
                }))
                // Where the plus stands (`point_at_ruler`): a click that
                // only closes a menu or ends a name puts no pin.
                .on_click(cx.listener(move |this, e: &ClickEvent, w, cx| {
                    if this.pin_spot.is_some_and(|(spot, _)| spot == layer)
                        && let Some(at) = this.order_at(e.position().x)
                    {
                        this.new_pin_on_layer(at, layer, w, cx);
                    }
                }))
                .can_drop(move |value, _, _| {
                    value
                        .downcast_ref::<PinDrag>()
                        .is_some_and(|d| d.book == book_id_drop && d.view == view_id_drop)
                })
                .on_drop::<PinDrag>(cx.listener(move |this, drag: &PinDrag, w, cx| {
                    cx.stop_propagation();
                    this.dropped_pin(drag, Some(layer), w, cx);
                }));
            if let (Some((spot, x)), Some(bounds)) = (self.pin_spot, self.bounds.get())
                && spot == layer
                && !cx.has_active_drag()
            {
                band =
                    band.cursor_pointer().child(
                        new_pin_mark(&theme, t(cx, keys::v3_timeline::NEW_PIN))
                            .left(px(f32::from(x - bounds.origin.x) - self.rail_width() + left)),
                    );
            }
            for pin in layer_pins {
                let pin_at = pin.at;
                let x = (pin_at - min) as f32 * unit;
                if editing_pin_id.as_deref() == Some(pin.id.as_str())
                    && let Some(edit) = &self.editing
                {
                    rendered_pin_editor = true;
                    let editor_x = x.clamp(left + 4.0, (left + visible - 188.0).max(left + 4.0));
                    band = band.child(
                        div()
                            .id("v3-timeline-editor")
                            .absolute()
                            .left(px(editor_x))
                            .top(px(PIN_EDITOR_TOP))
                            .w(px(180.0))
                            .role(gpui::Role::Group)
                            .aria_label(edit.field.read(cx).text())
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(|_, _, cx| cx.stop_propagation())
                            .child(edit.field.clone()),
                    );
                    continue;
                }
                if x < left - model::PIN_PILL_MAX - 24.0 || x > left + visible + 24.0 {
                    continue;
                }
                let room = row_starts
                    .get(&layer)
                    .and_then(|starts| starts.iter().find(|&&at| at > pin_at))
                    .map(|next| {
                        ((next - pin_at) as f32 * unit - model::PIN_PILL_GAP)
                            .clamp(PIN_LABEL_MIN, model::PIN_PILL_MAX)
                    })
                    .unwrap_or(model::PIN_PILL_MAX);
                let id = pin.id.clone();
                let bound_entry = pin.entry.clone();
                let bound_title = bound_entry
                    .as_deref()
                    .and_then(|eid| self.book.v3().and_then(|b| b.entry(eid)))
                    .map(|e| e.title.clone());
                let pin_color = pin
                    .color
                    .as_deref()
                    .and_then(color_of)
                    .unwrap_or(palette.accent);
                let drag = PinDrag {
                    book: self.book.id.clone(),
                    view: view.id.clone(),
                    pin: id.clone(),
                    title: pin.label.clone().into(),
                    color: pin_color,
                    max_w: room,
                    source_layer: layer,
                    grab: Rc::default(),
                };
                let pin_selector = format!("v3-pin-{id}");
                let weak_pin = cx.weak_entity();
                let hc_pin_id = id.clone();
                let hc_pin_label = pin.label.clone();
                let hc_bound_entry = bound_entry.clone();
                let hc_bound_title = bound_title.clone();
                let pin_btn = pin_pill(&theme, pin_color, room, pin.label.clone().into())
                    .id(SharedString::from(format!("v3-pin-{id}")))
                    .debug_selector(move || pin_selector)
                    .hover(move |s| s.border_color(pin_color.solid()).bg(pin_color.alpha(0.10)))
                    .role(gpui::Role::Button)
                    .aria_label(pin.label.clone())
                    .cursor_grab()
                    .on_click(cx.listener({
                        let id = id.clone();
                        let bound_entry = bound_entry.clone();
                        move |this, e: &ClickEvent, w, cx| {
                            cx.stop_propagation();
                            if (e.modifiers().platform || e.modifiers().control)
                                && let Some(entry) = &bound_entry
                            {
                                this.open(entry, e, cx);
                            } else if e.click_count() > 1 {
                                this.rename_pin(id.clone(), w, cx);
                            } else {
                                this.popup =
                                    Some(Popup::new(MenuOf::Pin(id.clone()), e.position()));
                                cx.notify();
                            }
                        }
                    }))
                    .on_drag(drag, |drag, offset, _, cx| {
                        drag.grab.set(f32::from(offset.x));
                        cx.new(|_| PinGhost {
                            title: drag.title.clone(),
                            color: drag.color,
                            max_w: drag.max_w,
                        })
                    });
                let pin_hover = HoverCard::new(
                    SharedString::from(format!("v3-pin-hc-{id}")),
                    pin_btn,
                    move |_, cx| {
                        let mut body = CardBody::new(
                            SharedString::from(format!("v3-pin-hc-body-{hc_pin_id}")),
                            hc_pin_label.clone(),
                        )
                        .mark(sand::Kind::Storyline, Some(pin_color));
                        if let Some(bt) = &hc_bound_title {
                            body = body.meta(bt.clone());
                        }
                        let mut rows = Vec::new();
                        if let Some(be) = &hc_bound_entry {
                            let w_open = weak_pin.clone();
                            let be = be.clone();
                            rows.push(
                                CardAction::new(
                                    SharedString::from(format!("v3-pin-hc-open-{hc_pin_id}")),
                                    Icon::ArrowIn,
                                    t(cx, keys::v3_shell::OPEN),
                                )
                                .on_click(move |e, _, cx| {
                                    let _ = w_open.update(cx, |this, cx| this.open(&be, e, cx));
                                })
                                .into_any_element(),
                            );
                        }
                        let w_ren = weak_pin.clone();
                        let rid = hc_pin_id.clone();
                        rows.push(
                            CardAction::new(
                                SharedString::from(format!("v3-pin-hc-ren-{hc_pin_id}")),
                                Icon::Edit,
                                t(cx, keys::v3_timeline::RENAME_PIN),
                            )
                            .on_click(move |_, w, cx| {
                                let _ = w_ren
                                    .update(cx, |this, cx| this.rename_pin(rid.clone(), w, cx));
                            })
                            .into_any_element(),
                        );
                        let w_del = weak_pin.clone();
                        let did = hc_pin_id.clone();
                        body.section(rows)
                            .section(vec![
                                CardAction::new(
                                    SharedString::from(format!("v3-pin-hc-del-{hc_pin_id}")),
                                    Icon::Trash,
                                    t(cx, keys::common::DELETE),
                                )
                                .danger()
                                .on_click(move |_, _, cx| {
                                    let _ = w_del
                                        .update(cx, |this, cx| this.delete_pin(did.clone(), cx));
                                })
                                .into_any_element(),
                            ])
                            .into_any_element()
                    },
                );
                band = band.child(
                    div()
                        .absolute()
                        .left(px(x))
                        .top(px(PIN_PILL_TOP))
                        .child(pin_hover)
                        .child(
                            canvas(
                                {
                                    let drawn = self.pin_bounds.clone();
                                    move |b, _, _| drawn.borrow_mut().push(b)
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .inset_0(),
                        ),
                );
            }
            if !rendered_pin_editor
                && fallback_layer == Some(layer)
                && let Some(edit) = self
                    .editing
                    .as_ref()
                    .filter(|e| matches!(e.kind, EditKind::PinLabel | EditKind::PinColor))
            {
                rendered_pin_editor = true;
                let editor_x = edit
                    .fallback_at
                    .map(|at| (at - min) as f32 * unit)
                    .unwrap_or(left + 12.0)
                    .clamp(left + 4.0, (left + visible - 188.0).max(left + 4.0));
                band = band.child(
                    div()
                        .id("v3-timeline-editor")
                        .absolute()
                        .left(px(editor_x))
                        .top(px(PIN_EDITOR_TOP))
                        .w(px(180.0))
                        .role(gpui::Role::Group)
                        .aria_label(edit.field.read(cx).text())
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(edit.field.clone()),
                );
            }
            ruler = ruler.child(band);
        }
        let content = div().w(px(width)).h_full().flex().flex_col().child(ruler);
        let mut tracks_col = div()
            .id("v3-timeline-vscroll")
            .flex_1()
            .min_h_0()
            .overflow_y_hidden()
            .track_scroll(&self.v_scroll)
            .flex()
            .flex_col();
        self.lane_rows.borrow_mut().clear();
        let active_entry = self.active_entry_id(cx);
        let pin_viewport = PinViewport {
            min,
            unit,
            left,
            visible,
        };
        for lane in lanes {
            let color = lane
                .color
                .as_deref()
                .and_then(color_of)
                .unwrap_or(palette.accent);
            let lane_rows_ref = self.lane_rows.clone();
            let probe_lane_id = lane.id.clone();
            let dbl_lane = lane.id.clone();
            let mut row = div()
                .id(SharedString::from(format!("v3-track-{}", lane.id)))
                .debug_selector({
                    let id = format!("v3-track-{}", lane.id);
                    move || id.clone()
                })
                .h(px(lane_h))
                .flex_none()
                .relative()
                .rounded(px(radius::MD))
                .border_b(px(surface::HAIRLINE))
                .border_color(palette.desk.solid())
                .child(
                    canvas(
                        move |b, _, _| {
                            let mut rows = lane_rows_ref.borrow_mut();
                            let top = f32::from(b.origin.y);
                            let h = f32::from(b.size.height);
                            if let Some(slot) =
                                rows.iter_mut().find(|(id, _, _)| id == &probe_lane_id)
                            {
                                slot.1 = top;
                                slot.2 = h;
                            } else {
                                rows.push((probe_lane_id.clone(), top, h));
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                    if e.click_count() == 2
                        && let Some(at) = this.order_at(e.position().x)
                    {
                        this.create_entry_in_lane_at(dbl_lane.clone(), Some(at), cx);
                    }
                }));
            let lane_id = lane.id.clone();
            let can_drop_lane = lane.id.clone();
            let page = self.page_host();
            row = row
                .role(gpui::Role::Group)
                .aria_label(dr_shell::strings::tf(
                    cx,
                    keys::v3_timeline::LANE_TRACK,
                    &[("name", &lane.title)],
                ))
                .can_drop(move |value, _, _| {
                    // Hanging the first card on a lane turns its 「收别处的
                    // 条目」 on in the same step (2026-12-04 作者定).
                    value.downcast_ref::<EntryDrag>().is_some_and(|drag| {
                        page.as_ref()
                            .is_some_and(|page| drag.matches(page) && drag.entry != can_drop_lane)
                    })
                })
                .on_drop::<EntryDrag>(cx.listener(move |this, drag, w, cx| {
                    this.dropped_entry(drag, lane_id.clone(), w, cx)
                }));
            row = row.children(pin_guide_lines(
                &view.pins,
                self.pin_drag_x,
                pin_viewport,
                palette,
                &format!("v3-pin-guide-{}", lane.id),
            ));
            for (i, clip) in lane.clips.iter().enumerate() {
                let effective_span = clip.span.unwrap_or(model::DEFAULT_SPAN);
                let x = (clip.at - min) as f32 * unit;
                let span_w = effective_span as f32 * unit;
                if x + span_w.max(NARROW_CARD) < left || x > left + visible {
                    continue;
                }
                let title = self
                    .book
                    .v3()
                    .and_then(|b| b.entry(&clip.entry))
                    .map(|e| e.title.clone())
                    .unwrap_or_default();
                // However far the scale is pinched in, a card keeps the
                // title's first whole character (`kernel-v5.md` §17), as
                // long as that does not reach over the next card.
                let wish = if span_w >= NARROW_CARD {
                    span_w
                } else {
                    span_w.max(model::card_min_width(
                        &title,
                        NARROW_PAD,
                        px(narrow_font(&theme)),
                        dr_ui::fonts::Role::Ui.font(dr_ui::fonts::weight::REGULAR),
                        window,
                    ))
                };
                let next = lane.clips.get(i + 1);
                let w =
                    model::drawn_length(wish, next.map(|next| (next.at - clip.at) as f32 * unit));
                let summary = (w >= 104. && lane_h >= 68.)
                    .then(|| {
                        self.book
                            .v3()
                            .and_then(|b| model::entry_summary(b, &clip.entry))
                    })
                    .flatten();
                let muted_clip = self
                    .book
                    .v3()
                    .is_some_and(|b| b.is_resting_or_discarded(&clip.entry));
                let finished_clip =
                    self.book.v3().and_then(|b| b.entry_status(&clip.entry)) == Some("finished");
                let is_active = active_entry.as_deref() == Some(clip.entry.as_str());
                // Where what is in the hand would land, or came from.
                let in_hand = match &self.dropping {
                    Some(moved) => {
                        moved.entry == clip.entry && moved.lane.as_ref() == Some(&lane.id)
                    }
                    None => self
                        .clip_drag
                        .as_ref()
                        .is_some_and(|d| d.entry == clip.entry && d.source_lane == lane.id),
                };
                let id = clip.entry.clone();
                // A preview can arrive before its hang is in the book.
                // Wait for the committed placement before editing it again.
                let can_edit_placement = self.can_edit_placement(&lane.id, &id);
                let drag = self.page_host().filter(|_| can_edit_placement).map(|page| {
                    let mut drag = EntryDrag::new(page, id.clone(), title.clone())
                        .with_timeline_clip(view.id.clone(), lane.id.clone());
                    drag.span = clip.span;
                    drag
                });
                let drop_lane = lane.id.clone();
                let can_drop_clip_lane = lane.id.clone();
                let page = self.page_host();
                let clip_selector = format!("v3-clip-{}-{id}", lane.id);
                let narrow_card = w < NARROW_CARD;
                let pad_x = if narrow_card {
                    NARROW_PAD.min(w / 4.0)
                } else {
                    8.0
                };
                let title_font_px = if narrow_card {
                    narrow_font(&theme)
                } else {
                    theme.scale.secondary
                };
                let avail_title_w = (w - pad_x * 2.0).max(0.0);
                let shown_title = model::slice_whole_chars(
                    &title,
                    avail_title_w,
                    px(title_font_px),
                    dr_ui::fonts::Role::Ui.font(dr_ui::fonts::weight::REGULAR),
                    window,
                );
                let spring_entity = cx.entity();
                let spring_lane = lane.id.clone();
                let spring_entry = id.clone();
                let spring_title = SharedString::from(title.clone());
                let spring_h = (lane_h - 6.0).max(16.0);
                let ghost_over = self.bounds.clone();
                let clip_body = glass::glass_box(
                    SharedString::from(clip_selector.clone()),
                    Kind::Rest,
                    Mode::default(),
                    is_active,
                    Spec::new(Tone::Color(color), radius::MD),
                    window,
                    cx,
                )
                .debug_selector(move || clip_selector.clone())
                .w(px(w))
                .h(px(spring_h))
                .flex()
                .when(summary.is_some(), |b| {
                    b.flex_col().justify_center().items_start()
                })
                .when(summary.is_none(), |b| b.items_center())
                .overflow_hidden()
                .text_color(color.solid())
                .role(gpui::Role::Button)
                .aria_label(title.clone())
                .when(can_edit_placement, |body| body.cursor_grab())
                .px(px(pad_x))
                .child({
                    let title_id = format!("v3-clip-title-{}-{id}", lane.id);
                    div()
                        .id(SharedString::from(title_id.clone()))
                        .debug_selector(move || title_id)
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .flex()
                        .items_center()
                        .gap(px(3.0))
                        .type_px(title_font_px, theme.scale.line_caption)
                        .when(finished_clip && w >= 36., |el| {
                            el.child(sand::icon(Icon::Check, 10., color.solid()))
                        })
                        .child(shown_title)
                })
                .when_some(summary, |body, sum| {
                    body.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .overflow_hidden()
                            .line_clamp(2)
                            .text_ellipsis()
                            .type_px(theme.scale.caption, theme.scale.line_caption)
                            .text_color(palette.ink(3).solid())
                            .child(dr_ui::text::wrapped(sum)),
                    )
                })
                .on_click(cx.listener({
                    let id = id.clone();
                    move |this, e, _, cx| {
                        cx.stop_propagation();
                        this.open(&id, e, cx);
                    }
                }))
                .can_drop(move |value, _, _| {
                    value.downcast_ref::<EntryDrag>().is_some_and(|drag| {
                        page.as_ref().is_some_and(|page| {
                            drag.matches(page) && drag.entry != can_drop_clip_lane
                        })
                    })
                })
                .on_drop::<EntryDrag>(cx.listener(move |this, drag, w, cx| {
                    this.dropped_entry(drag, drop_lane.clone(), w, cx)
                }))
                .when_some(drag, |body, drag| {
                    body.on_drag(drag, move |drag, offset, window, cx| {
                        drag.set_grab(f32::from(offset.x));
                        let ptr = window.mouse_position();
                        let grab = (f32::from(offset.x), f32::from(offset.y));
                        spring_entity.update(cx, |this, cx| {
                            this.start_clip_spring_drag(
                                spring_entry.clone(),
                                spring_lane.clone(),
                                spring_title.clone(),
                                color,
                                w,
                                spring_h,
                                grab,
                                ptr,
                                cx,
                            );
                        });
                        cx.new(|_| Ghost {
                            title: drag.title.clone(),
                            hide_over: Some(ghost_over.clone()),
                        })
                    })
                });
                // Either edge of a card makes it longer or shorter, the
                // other edge staying put (2026-12-06, the author: 「底栏里面
                // 的node左侧不能resize了，补回去。」). The right edge keeps
                // the selector it always had; the left one is
                // `v3-resize-start-…`.
                let handles: Vec<AnyElement> = [PinEnd::Start, PinEnd::End]
                    .into_iter()
                    .map(|side| {
                        let which = if side == PinEnd::Start { "start-" } else { "" };
                        let resize_selector =
                            format!("v3-resize-{which}{}-{}", lane.id, clip.entry);
                        let resize_focus = window
                            .use_keyed_state(
                                SharedString::from(format!(
                                    "v3-resize-focus-{which}{}-{}",
                                    lane.id, clip.entry
                                )),
                                cx,
                                |_, cx| cx.focus_handle(),
                            )
                            .read(cx)
                            .clone();
                        let (taken, nudged) = (id.clone(), id.clone());
                        let pressed_focus = resize_focus.clone();
                        div()
                            .id(SharedString::from(resize_selector.clone()))
                            .debug_selector(move || resize_selector.clone())
                            .track_focus(&resize_focus)
                            .tab_index(0)
                            .absolute()
                            .when(side == PinEnd::Start, |el| el.left_0())
                            .when(side == PinEnd::End, |el| el.right_0())
                            .top_0()
                            .bottom_0()
                            .w(px(6.0_f32.min(w / 3.0)))
                            .cursor_col_resize()
                            .role(gpui::Role::Slider)
                            .aria_label(t(cx, keys::v3_timeline::RESIZE))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                                    // The press goes no further, so the
                                    // handle takes the keyboard itself: the
                                    // arrows move the edge from here.
                                    window.focus(&pressed_focus, cx);
                                    this.start_resize(&taken, side, e.position.x, cx);
                                    cx.stop_propagation();
                                }),
                            )
                            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, _, cx| {
                                let step = if e.keystroke.modifiers.shift {
                                    2.0
                                } else {
                                    0.5
                                };
                                let delta = match e.keystroke.key.as_str() {
                                    "left" => -step,
                                    "right" => step,
                                    _ => return,
                                };
                                cx.stop_propagation();
                                // The arrows move the edge they are on.
                                this.nudge_edge(&nudged, side, delta, cx);
                            }))
                            .into_any_element()
                    })
                    .collect();
                let clip_trigger = div().w(px(w)).h(px(spring_h)).child(clip_body);
                let clip_hover = match (
                    self.ws.upgrade(),
                    id.parse().ok().map(|entry_id| Target::Entry {
                        id: entry_id,
                        module: None,
                    }),
                ) {
                    (Some(ws), Some(target)) => dr_shell::workspace::page_hover_card(
                        SharedString::from(format!("v3-clip-hc-{}-{id}", lane.id)),
                        clip_trigger,
                        &target,
                        &ws,
                        self.clip_card_rows_for(
                            &cx.weak_entity(),
                            &lane.id,
                            &id,
                            can_edit_placement,
                            cx,
                        ),
                        cx,
                    ),
                    _ => clip_trigger.into_any_element(),
                };
                let mut slab = div()
                    .id(SharedString::from(format!(
                        "v3-placement-{}-{}",
                        lane.id, clip.entry
                    )))
                    .absolute()
                    .left(px(x))
                    .top(px(3.))
                    .bottom(px(3.))
                    .w(px(w))
                    .when(in_hand, |el| el.opacity(0.25))
                    .when(!in_hand && muted_clip, |el| el.opacity(0.55))
                    .role(gpui::Role::Group)
                    .aria_label(title)
                    .child(div().relative().size_full().child(clip_hover));
                if can_edit_placement {
                    slab = slab.children(handles);
                }
                // Its length is part of what glides: made longer or shorter,
                // a card's other edge stays put instead of sliding along.
                let gliding = use_glide(
                    SharedString::from(format!("v3-clip-glide-{}-{id}-{effective_span}", lane.id)),
                    window,
                    cx,
                );
                row = row.child(glide(gliding, arranged, slab));
            }
            tracks_col = tracks_col.child(paper::flat_surface(palette.paper, row));
        }
        // The room under the last lane, where the name column's plus
        // stands: nothing is dropped there any more (2026-12-04 作者定：
        // a lane joins the view by moving into the bound level).
        let hidden_count = self.hidden_lane_count();
        tracks_col = tracks_col.child(
            div()
                .id("v3-empty-lanes-drop")
                .debug_selector(|| "v3-empty-lanes-drop".into())
                .relative()
                .flex_1()
                .min_h(px(lane_h.max(model::PLUS_ROW)))
                .children(pin_guide_lines(
                    &view.pins,
                    self.pin_drag_x,
                    pin_viewport,
                    palette,
                    "v3-empty-pin-guide",
                ))
                .when(lanes.is_empty() && hidden_count > 0, |el| {
                    el.flex()
                        .items_start()
                        .pt(px(space::S3))
                        .pl(px(left.max(0.0) + space::S3))
                        .child(
                            Button::new(
                                "v3-empty-restore-hidden-lanes",
                                dr_shell::strings::tf(
                                    cx,
                                    keys::v3_timeline::RESTORE_HIDDEN_LANES,
                                    &[("count", &hidden_count)],
                                ),
                            )
                            .small()
                            .icon(Icon::Rotate)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.restore_hidden_lanes(cx);
                            })),
                        )
                }),
        );
        div()
            .id("v3-timeline-scroll")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_x_hidden()
            .track_scroll(&self.scroll)
            .child(content.child(tracks_col))
            .on_drop::<PinDrag>(cx.listener(|this, drag: &PinDrag, w, cx| {
                this.dropped_pin(drag, None, w, cx);
            }))
            .on_pinch(cx.listener(|this, e, w, cx| this.pinch(e, w, cx)))
            .into_any_element()
    }
}

pub(super) const PIN_GUIDE_ALPHA: f32 = 0.48;

fn pin_color(
    pin: &dr_workspace::commands::v3::types::TimelinePin,
    palette: &dr_ui::tokens::Palette,
) -> dr_ui::tokens::Rgb {
    pin.color
        .as_deref()
        .and_then(color_of)
        .unwrap_or(palette.accent)
}

#[derive(Clone, Copy)]
struct PinViewport {
    min: f64,
    unit: f32,
    left: f32,
    visible: f32,
}

fn pin_guide_lines(
    pins: &[dr_workspace::commands::v3::types::TimelinePin],
    pin_drag_x: Option<f32>,
    viewport: PinViewport,
    palette: &dr_ui::tokens::Palette,
    selector_prefix: &str,
) -> Vec<AnyElement> {
    let mut lines = Vec::new();
    if let Some(guide_x) = pin_drag_x {
        lines.push(
            div()
                .absolute()
                .left(px(guide_x))
                .top_0()
                .bottom_0()
                .w(px(1.5))
                .bg(palette.accent.alpha(0.7))
                .into_any_element(),
        );
    }
    for pin in pins {
        if !pin.at.is_finite() {
            continue;
        }
        let x = (pin.at - viewport.min) as f32 * viewport.unit;
        if x >= viewport.left && x <= viewport.left + viewport.visible {
            let color = pin_color(pin, palette);
            let sel = format!("{selector_prefix}-{}", pin.id);
            lines.push(
                div()
                    .debug_selector(move || sel.clone())
                    .absolute()
                    .left(px(x))
                    .top_0()
                    .bottom_0()
                    .w(px(1.0))
                    .bg(color.alpha(PIN_GUIDE_ALPHA))
                    .into_any_element(),
            );
        }
    }
    lines
}

const PIN_PILL_H: f32 = 20.0;
const PIN_PILL_TOP: f32 = (model::PIN_ROW - PIN_PILL_H) * 0.5 - surface::HAIRLINE;
const PIN_EDITOR_TOP: f32 = 2.0;
/// Minimum width of a pin's pill so there is always a comfortable hit target.
const PIN_LABEL_MIN: f32 = 36.0;
/// Under this a card is narrow: little padding, a smaller title.
const NARROW_CARD: f32 = 44.0;
/// A narrow card's padding on each side.
const NARROW_PAD: f32 = 2.0;

/// A narrow card's title size.
fn narrow_font(theme: &Theme) -> f32 {
    (theme.scale.caption - 1.0).max(11.0)
}

impl Render for Timeline {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        self.density = theme.density;
        self.follow_phone(cx);
        let dock = theme.density.dock();
        self.follow_fill(cx);
        if self.phone {
            return self.phone_view(&theme, window, cx);
        }
        // Let go somewhere that told nobody here: nothing lands any more.
        if !cx.has_active_drag() {
            self.dropping = None;
        }
        let lanes = self.drawn_lanes();
        let arranged = self.arrange(&lanes);
        let body = self.bounds.clone();
        let mouse = cx.weak_entity();
        let lane_h = self.scale_for(dock).band.round();
        let layer_count = self.view().map_or(1, |view| self.ruler_layer_count(view));
        let ruler_h = model::ruler_height(layer_count);
        let edit_focus = self.editing.as_ref().map(|e| e.field.focus_handle(cx));
        let mut panel = InlineEdit::wrap_outside_blur(
            div()
                .size_full()
                .flex()
                .flex_col()
                .font_role(FontRole::Ui)
                .type_px(theme.scale.secondary, theme.scale.line_body),
            edit_focus,
        )
        .child(self.header(&lanes, lane_h, ruler_h, window, cx));
        let spring_overlay = if let Some(drag) = &mut self.clip_drag {
            let now = drag.started.elapsed().as_secs_f32();
            let moving = drag.spring.step(now);
            if moving {
                dr_ui::anim::keep_going(true, window);
            }
            self.bounds.get().map(|b| {
                let lx = drag.spring.x - f32::from(b.origin.x);
                let ly = drag.spring.y - f32::from(b.origin.y);
                let color = drag.color;
                div()
                    .debug_selector(|| "v3-drag-slab".into())
                    .absolute()
                    .left(px(lx))
                    .top(px(ly))
                    .w(px(drag.width))
                    .h(px(drag.height))
                    .px(px(space::S3))
                    .rounded(px(radius::MD))
                    .bg(color.alpha(0.22))
                    .border(px(surface::HAIRLINE))
                    .border_color(color.solid())
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .text_color(color.solid())
                    .type_px(theme.scale.secondary, theme.scale.line_caption)
                    .child(drag.title.clone())
                    .into_any_element()
            })
        } else {
            None
        };
        if let Some(view) = self.view() {
            let pin_rows = model::pin_rows(&view.pins);
            let mut layer_pin_counts = vec![0usize; layer_count];
            for &row in pin_rows.values() {
                if let Some(count) = layer_pin_counts.get_mut(row) {
                    *count += 1;
                }
            }
            let scroll_handle = self.scroll.clone();
            let v_scroll_handle = self.v_scroll.clone();
            let last_viewport = self.last_viewport.clone();
            let sync_me = cx.weak_entity();
            panel = panel.child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    // One wheel for the whole body, one way a gesture
                    // (`Timeline::wheel`): the three scroll boxes in it
                    // clip but do not take the wheel themselves.
                    .on_scroll(cx.listener(|this, e, w, cx| this.wheel(e, w, cx)))
                    .on_drag_move::<EntryDrag>(cx.listener(Self::clip_drag_moved))
                    .on_drag_move::<PinDrag>(cx.listener(|this, e, _, cx| {
                        this.pin_drag_moved(e, cx);
                    }))
                    .child(self.rails(
                        view,
                        &lanes,
                        lane_h,
                        ruler_h,
                        layer_count,
                        &layer_pin_counts,
                        window,
                        cx,
                    ))
                    .child(self.tracks(
                        view,
                        &lanes,
                        lane_h,
                        ruler_h,
                        layer_count,
                        &pin_rows,
                        arranged,
                        window,
                        cx,
                    ))
                    .children(spring_overlay)
                    .child(
                        canvas(
                            move |b, window, cx| {
                                body.set(Some(b));
                                let cur = (
                                    f32::from(scroll_handle.bounds().size.width),
                                    f32::from(scroll_handle.max_offset().x),
                                    f32::from(v_scroll_handle.bounds().size.height),
                                    f32::from(v_scroll_handle.max_offset().y),
                                );
                                let prev = last_viewport.get();
                                if (cur.0 - prev.0).abs() > 0.5
                                    || (cur.1 - prev.1).abs() > 0.5
                                    || (cur.2 - prev.2).abs() > 0.5
                                    || (cur.3 - prev.3).abs() > 0.5
                                {
                                    last_viewport.set(cur);
                                    let sync_me = sync_me.clone();
                                    window.defer(cx, move |_, cx| {
                                        sync_me.update(cx, |_, cx| cx.notify()).ok();
                                    });
                                }
                            },
                            move |_, _, window, _| {
                                let moved = mouse.clone();
                                window.on_mouse_event(
                                    move |event: &MouseMoveEvent, phase, _, cx| {
                                        if phase == DispatchPhase::Capture {
                                            moved
                                                .update(cx, |this, cx| {
                                                    let held = event.pressed_button
                                                        == Some(MouseButton::Left);
                                                    if this.minimap_drag.is_some() {
                                                        if held {
                                                            this.minimap_drag_moved(
                                                                event.position,
                                                                cx,
                                                            );
                                                            cx.stop_propagation();
                                                        } else {
                                                            this.minimap_drag_ended(cx);
                                                        }
                                                    } else if this.rail_resize.is_some() {
                                                        if held {
                                                            this.rail_resize_moved(
                                                                event.position.x,
                                                                cx,
                                                            );
                                                            cx.stop_propagation();
                                                        } else {
                                                            this.rail_resize_ended(cx);
                                                        }
                                                    } else if this.lane_resize.is_some() {
                                                        if held {
                                                            this.lane_resize_moved(
                                                                event.position.y,
                                                                cx,
                                                            );
                                                            cx.stop_propagation();
                                                        } else {
                                                            this.lane_resize_ended(cx);
                                                        }
                                                    } else if this.resize.is_some() {
                                                        if held {
                                                            this.resize_moved(event.position, cx);
                                                            cx.stop_propagation();
                                                        } else {
                                                            this.resize = None;
                                                            cx.notify();
                                                        }
                                                    }
                                                })
                                                .ok();
                                        }
                                    },
                                );
                                let ended = mouse.clone();
                                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                                    if phase == DispatchPhase::Capture
                                        && event.button == MouseButton::Left
                                    {
                                        ended
                                            .update(cx, |this, cx| {
                                                if this.minimap_drag.is_some() {
                                                    this.minimap_drag_ended(cx);
                                                    cx.stop_propagation();
                                                } else if this.rail_resize.is_some() {
                                                    this.rail_resize_ended(cx);
                                                    cx.stop_propagation();
                                                } else if this.lane_resize.is_some() {
                                                    this.lane_resize_ended(cx);
                                                    cx.stop_propagation();
                                                } else if this.resize.is_some() {
                                                    this.resize_ended(event.position, cx);
                                                    cx.stop_propagation();
                                                }
                                            })
                                            .ok();
                                    } else if phase == DispatchPhase::Bubble
                                        && event.button == MouseButton::Left
                                    {
                                        ended
                                            .update(cx, |this, cx| {
                                                let mut changed = false;
                                                if this.clip_drag.take().is_some() {
                                                    changed = true;
                                                }
                                                if this.dropping.take().is_some() {
                                                    changed = true;
                                                }
                                                if this.pin_drag_x.take().is_some() {
                                                    changed = true;
                                                }
                                                if changed {
                                                    cx.notify();
                                                }
                                            })
                                            .ok();
                                    }
                                });
                            },
                        )
                        .absolute()
                        .left_0()
                        .top_0()
                        .size_full(),
                    ),
            );
        }
        paper::flat_surface(theme.palette.desk, panel.children(self.popup(window, cx)))
            .into_any_element()
    }
}

/// The plus under the pointer on the empty part of the ruler: a pin yet to
/// be, its left edge where the pin's will be, the sign clear of the arrow.
fn new_pin_mark(theme: &Theme, label: SharedString) -> Stateful<Div> {
    let palette = theme.palette;
    div()
        .id("v3-new-pin")
        .debug_selector(|| "v3-new-pin".into())
        .role(gpui::Role::Button)
        .aria_label(label)
        .absolute()
        .top(px(PIN_PILL_TOP))
        .h(px(PIN_PILL_H))
        .w(px(40.0))
        .pl(px(space::S3))
        .rounded(px(radius::SM))
        .bg(palette.paper.solid())
        .border(px(surface::HAIRLINE))
        .border_color(palette.hairline())
        .flex()
        .items_center()
        .justify_center()
        .child(sand::icon(Icon::Plus, 12.0, palette.ink(1).solid()))
}

fn pin_pill(theme: &Theme, pin_color: dr_ui::tokens::Rgb, max_w: f32, label: SharedString) -> Div {
    let (palette, s) = (theme.palette, theme.scale);
    div()
        .h(px(PIN_PILL_H))
        .px(px(space::S2))
        .max_w(px(max_w))
        .rounded(px(radius::SM))
        .bg(palette.paper.solid())
        .border(px(surface::HAIRLINE))
        .border_color(pin_color.alpha(0.45))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .child(
            div()
                .flex_none()
                .size(px(5.0))
                .rounded_full()
                .bg(pin_color.solid()),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_role(FontRole::Ui)
                .font_weight(dr_ui::fonts::weight::MEDIUM)
                .type_px(s.micro, s.line_micro)
                .text_color(palette.ink(1).solid())
                .child(label),
        )
}

struct PinGhost {
    title: SharedString,
    color: dr_ui::tokens::Rgb,
    max_w: f32,
}
impl Render for PinGhost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        pin_pill(&theme, self.color, self.max_w, self.title.clone())
            .debug_selector(|| "v3-pin-drag-ghost".into())
            .ui_root()
    }
}

struct Ghost {
    title: SharedString,
    /// The timeline's bounds, for a card dragged out of its lane: over
    /// them nothing follows the hand, the card's own slab already moves in
    /// the lanes (2026-12-03: the author asked for that one only); past
    /// them, on the way to the left column, the ghost shows.
    hide_over: Option<Rc<Cell<Option<Bounds<Pixels>>>>>,
}
impl Render for Ghost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self
            .hide_over
            .as_ref()
            .and_then(|over| over.get())
            .is_some_and(|over| over.contains(&window.mouse_position()))
        {
            return div().into_any_element();
        }
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        glass::glass_box(
            "v3-drag-ghost",
            Kind::Rest,
            Mode::default(),
            false,
            Spec::new(Tone::Clear, radius::MD),
            window,
            cx,
        )
        .debug_selector(|| "v3-drag-ghost".into())
        .w(px(90.))
        .h(px(30.))
        .px(px(space::S3))
        .rounded(px(radius::MD))
        .bg(p.paper.solid())
        .flex()
        .items_center()
        .overflow_hidden()
        .ui_root()
        .type_px(theme.scale.secondary, theme.scale.line_caption)
        .text_color(p.ink(2).solid())
        .child(div().min_w_0().truncate().child(self.title.clone()))
        .into_any_element()
    }
}
