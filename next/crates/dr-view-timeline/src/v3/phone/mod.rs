//! The timeline as a phone draws it (the shell's drawer at the window's
//! foot). At its half the drawer is wide and low, so the story runs across
//! it, a lane a row; filled it is tall, so the same story runs down it, a
//! lane a column, with the pins at the left. Everything is laid out once,
//! by [`Sheet`], whichever way it runs, from the same view, lanes and pins
//! the desktop draws.
//!
//! What a pointer does by resting, dragging and right at the edges a finger
//! does by a tap (the thing's card), a hold ([`hand`]) and a pan; what the
//! head has no room for is in its 「…」.

mod hand;
mod menus;
mod sheet;

pub(super) use hand::Held;
pub use sheet::{Run, Sheet};

use super::render::PIN_GUIDE_ALPHA;
use super::*;
use dr_shell::{book::color_of, pages::PageMenuHost, v3::card};
use dr_ui::{
    Theme,
    components::{
        Button, HoverCard, InlineEdit, MenuItem, PanelIconButton, RowIcon,
        menu::{float_shadow, section_label, separator},
        paper,
        reorder::{glide, use_glide},
    },
    fonts::{Role as FontRole, weight},
    sand::{self, Icon},
    style::DrStyled,
    tokens::{Rgb, space, surface},
    touch,
};
use dr_workspace::commands::v3::types::TimelinePin;
use hand::Thing;
use sheet::Slab;

/// One press of the zoom.
const ZOOM: f32 = 1.25;
/// The corners of what lies flat on the lanes.
const FLAT: f32 = 3.0;
/// From this many rows a card also says what its entry is about.
const ABOUT_ROWS: f32 = 4.0;
/// The longest a pin's name runs: along its line at the half, and down the
/// pins' column filled (five rows of it).
const PIN_ACROSS: f32 = model::PIN_PILL_MAX;
const PIN_ROWS: usize = 5;
const PIN_PAD: f32 = 7.0;
/// The least a finger is given along the story to find a pin.
const PIN_HIT: f32 = 44.0;

/// The kind and colour an entry is marked with.
fn mark_of(book: &Book, entry: &str) -> (sand::Kind, Option<Rgb>) {
    book.v3()
        .and_then(|b| b.appearance(entry))
        .map_or((sand::Kind::Storyline, None), |a| {
            (a.sand, a.color.as_deref().and_then(color_of))
        })
}

/// What a lane's name takes on one row over its column, its mark and the
/// room round them included.
fn lane_name_width(name: &str, theme: &Theme, window: &Window) -> f32 {
    let name = SharedString::from(name.to_owned());
    let run = gpui::TextRun {
        len: name.len(),
        font: FontRole::Ui.font(weight::REGULAR),
        color: gpui::Hsla::transparent_black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .layout_line(&name, px(theme.scale.caption), &[run], None);
    f32::from(line.width).ceil() + 1.0 + sand::MARK_SLOT + space::S2 + 2.0 * space::S1
}

fn at(slab: Slab) -> Div {
    div()
        .absolute()
        .left(px(slab.left))
        .top(px(slab.top))
        .w(px(slab.width))
        .h(px(slab.height))
}

/// A head's button, to be found by its name in a test.
fn spotted(name: &'static str, button: PanelIconButton) -> gpui::Div {
    div()
        .flex_none()
        .debug_selector(move || name.into())
        .child(button)
}

impl Timeline {
    /// The way the story runs now.
    fn run(&self) -> Run {
        if self.filled { Run::Down } else { Run::Across }
    }

    /// Lays the timeline out in a body of `room` px.
    fn lay_out(
        &self,
        view: &TimelineView,
        lanes: &[model::Lane],
        room: (f32, f32),
        theme: &Theme,
        window: &Window,
    ) -> Sheet {
        let run = self.run();
        let layers = self.ruler_layer_count(view);
        let (min, _) = model::extent(view);
        let last = lanes
            .iter()
            .flat_map(|lane| &lane.clips)
            .map(|clip| clip.at + clip.span.unwrap_or(model::DEFAULT_SPAN))
            .chain(view.pins.iter().map(|pin| pin.at))
            .filter(|at| at.is_finite())
            .fold(min, f64::max);
        let scale = self.active();
        Sheet {
            run,
            min,
            units: last - min,
            unit: scale.unit(),
            lane: match run {
                Run::Across => {
                    let row = self.density.dock().row_height * (scale.band / model::ROW);
                    row.clamp(model::BAND_RANGE.0, model::BAND_RANGE.1).round()
                }
                Run::Down => Sheet::column(
                    lanes.len(),
                    room.0 - Sheet::pins_width(run, layers),
                    lanes
                        .iter()
                        .map(|lane| lane_name_width(&lane.title, theme, window))
                        .fold(0.0, f32::max),
                ),
            },
            lanes: lanes.len(),
            layers,
        }
    }

    /// What of the scale the drawer's start shows (nothing drawn yet, or
    /// not scrolled: none).
    pub(super) fn first_shown(&self) -> Option<f64> {
        let sheet = self.sheet?;
        let (along, _) = self.gone_by(sheet.run);
        (along > 1.0).then(|| sheet.at(along))
    }

    /// Goes on from `from` in the state just entered, before it is drawn.
    pub(super) fn go_on_from(&mut self, from: f64) {
        let Some(min) = self.view().map(|view| model::extent(view).0) else {
            return;
        };
        let along = (from - min) as f32 * self.active().unit();
        self.scroll_sheet_to(self.run(), along, 0.0);
    }

    pub(super) fn phone_view(
        &mut self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.hand_frame(window);
        let lanes = self.drawn_lanes();
        let arranged = self.arrange(&lanes);
        let edit_focus = self.editing.as_ref().map(|e| e.field.focus_handle(cx));
        let room = self.bounds.get().map_or_else(
            || {
                let window = window.viewport_size();
                (f32::from(window.width), f32::from(window.height) * 0.4)
            },
            |body| (f32::from(body.size.width), f32::from(body.size.height)),
        );
        // As long as the story is at rest: a card carried along the sheet's
        // end must not make more of it to be carried along.
        let sheet = self
            .view()
            .map(|view| self.lay_out(view, &self.lanes(), room, theme, window));
        self.sheet = sheet;
        self.follow_new_lane(lanes.len());
        let mut panel = InlineEdit::wrap_outside_blur(
            div()
                .size_full()
                .flex()
                .flex_col()
                .font_role(FontRole::Ui)
                .type_px(theme.scale.secondary, theme.scale.line_body)
                .text_color(theme.palette.ink(1).solid()),
            edit_focus,
        )
        .child(self.phone_head(theme, cx));
        if let (Some(sheet), Some(view)) = (sheet, self.view()) {
            panel = panel
                .children(self.phone_minimap(&sheet, view, &lanes, theme, cx))
                .child(self.phone_body(&sheet, view, &lanes, room, arranged, theme, window, cx));
        }
        let popup = self.phone_popup(theme, window, cx);
        paper::flat_surface(theme.palette.desk, panel.children(popup)).into_any_element()
    }

    /// The one row over the timeline: the view, the scale, the way back to
    /// the entry being written, the plus, and 「…」 for the rest. A name
    /// being written takes the whole row: the keyboard covers the rest.
    fn phone_head(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (p, s) = (theme.palette, theme.scale);
        let dock = theme.density.dock();
        let row = div()
            .id("v3-timeline-header")
            .debug_selector(|| "v3-timeline-header".into())
            .relative()
            .h(px(dock.head_height))
            .flex_none()
            .flex()
            .items_center()
            .pl(px(dock.pad_x + 2.0))
            .pr(px(space::S3));
        if let Some(edit) = &self.editing {
            return row
                .pr(px(dock.pad_x))
                .child(
                    div()
                        .id("v3-timeline-editor")
                        .debug_selector(|| "v3-timeline-editor".into())
                        .flex_1()
                        .min_w_0()
                        .role(gpui::Role::Group)
                        .aria_label(edit.field.read(cx).text())
                        .child(edit.field.clone()),
                )
                .into_any_element();
        }
        let name = self.view().map_or_else(
            || t(cx, keys::v3_timeline::VIEWS),
            |view| view.name.clone().into(),
        );
        let zoom = format!("{}%", (self.zoom() * 100.0).round() as i32);
        let has_view = self.view().is_some();
        let popup = |of: fn() -> MenuOf| {
            cx.listener(move |this, e: &ClickEvent, _, cx| {
                this.popup = Some(Popup::new(of(), e.position()));
                cx.notify();
            })
        };
        let (views, place, more) = (
            popup(|| MenuOf::Views),
            popup(|| MenuOf::Place),
            popup(|| MenuOf::ViewActions),
        );
        row.child(
            div()
                .id("v3-timeline-views")
                .debug_selector(|| "v3-timeline-views".into())
                .role(gpui::Role::Button)
                .aria_label(name.clone())
                .h_full()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(space::S1))
                .type_px(s.emphasis, s.line_title)
                .weight(weight::MEDIUM)
                .child(div().min_w_0().truncate().child(name))
                .child(sand::icon(Icon::ChevronDown, 13., p.ink(3).solid()))
                .on_click(views),
        )
        .when(has_view, |row| {
            row.child(
                // One thing in a ring, apart from the plus beside it; the
                // buttons reach past the ring, as tall as a finger wants.
                div()
                    .relative()
                    .flex_none()
                    .flex()
                    .items_center()
                    .mr(px(space::S1))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(px(5.0))
                            .bottom(px(5.0))
                            .rounded_full()
                            .border(px(surface::HAIRLINE))
                            .border_color(p.hairline()),
                    )
                    .child(spotted(
                        "v3-timeline-zoom-out",
                        PanelIconButton::new("v3-timeline-zoom-out", Icon::Minus)
                            .label(t(cx, keys::material_editor::ZOOM_OUT))
                            .on_click(
                                cx.listener(|this, _, _, cx| this.zoom_press(1.0 / ZOOM, cx)),
                            ),
                    ))
                    .child(
                        div()
                            .id("v3-timeline-zoom")
                            .debug_selector(|| "v3-timeline-zoom".into())
                            .role(gpui::Role::Button)
                            .aria_label(zoom.clone())
                            .h(px(theme.density.controls().panel))
                            .min_w(px(36.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .tabular_nums()
                            .type_px(s.caption - 1.0, s.line_caption)
                            .text_color(p.ink(3).solid())
                            .child(zoom)
                            .on_click(cx.listener(|this, _, _, cx| {
                                let back = 1.0 / this.zoom();
                                this.zoom_press(back, cx);
                            })),
                    )
                    .child(spotted(
                        "v3-timeline-zoom-in",
                        PanelIconButton::new("v3-timeline-zoom-in", Icon::Plus)
                            .label(t(cx, keys::material_editor::ZOOM_IN))
                            .on_click(cx.listener(|this, _, _, cx| this.zoom_press(ZOOM, cx))),
                    )),
            )
        })
        .child(spotted(
            "v3-timeline-locate",
            PanelIconButton::new("v3-timeline-locate", Icon::Locate)
                .label(t(cx, keys::v3_timeline::LOCATE_CURRENT))
                .disabled(self.active_entry_id(cx).is_none())
                .on_click(cx.listener(|this, _, _, cx| this.locate_current_entry(cx))),
        ))
        .child(spotted(
            "v3-timeline-place",
            PanelIconButton::new("v3-timeline-place", Icon::Plus)
                .label(t(cx, keys::v3_timeline::PLACE_ENTRY))
                .disabled(!has_view)
                .on_click(place),
        ))
        .child(spotted(
            "v3-timeline-view-actions",
            PanelIconButton::new("v3-timeline-view-actions", Icon::More)
                .label(t(cx, keys::v3_timeline::VIEW_ACTIONS))
                .disabled(!has_view)
                .on_click(more),
        ))
        // It stands still while the lanes coast: a tap on it counts.
        .child(touch::fixed())
        .into_any_element()
    }

    /// The head's zoom: around the middle of what shows (two fingers do it
    /// round what is between them, [`Self::pinched`]).
    fn zoom_press(&mut self, by: f32, cx: &mut Context<Self>) {
        let (room, _) = self.sheet_room(self.run());
        self.zoom_sheet(by, room * 0.5);
        self.remember(cx);
        cx.notify();
    }

    /// The whole timeline small, under the head: only while the story runs
    /// across, as the little map does, and only once asked for in 「…」.
    fn phone_minimap(
        &self,
        sheet: &Sheet,
        view: &TimelineView,
        lanes: &[model::Lane],
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if sheet.run == Run::Down {
            return None;
        }
        let ruler = Sheet::pins_width(sheet.run, sheet.layers);
        let map = self.header_minimap(view, lanes, sheet.lane, ruler, theme, cx)?;
        Some(
            div()
                .flex_none()
                .relative()
                .px(px(theme.density.dock().pad_x))
                .pb(px(space::S3))
                .on_scroll(cx.listener(|this, e: &ScrollEvent, window, cx| {
                    let Some(map) = this.minimap_bounds.get() else {
                        return;
                    };
                    // The map is this many times smaller than what it shows.
                    let whole =
                        f32::from(this.scroll.bounds().size.width + this.scroll.max_offset().x);
                    let by = whole / f32::from(map.size.width).max(1.0);
                    let (along, across) = this.gone_by(Run::Across);
                    let to = along + f32::from(touch::pan_delta(e).x) * by;
                    let end = f32::from(this.scroll.max_offset().x).max(0.0);
                    let to = to.clamp(0.0, end);
                    this.scroll_sheet_to(Run::Across, to, across);
                    cx.stop_propagation();
                    this.remember(cx);
                    cx.notify();
                    this.panned(e, to != along, window, cx);
                }))
                .child(touch::pans_sideways())
                .child(map)
                .into_any_element(),
        )
    }

    /// The lanes, their names and the pins: two strips held still along
    /// their own way (names beside the lanes, pins along the story) round
    /// the sheet a finger moves.
    #[allow(clippy::too_many_arguments)]
    fn phone_body(
        &self,
        sheet: &Sheet,
        view: &TimelineView,
        lanes: &[model::Lane],
        room: (f32, f32),
        arranged: u64,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme.palette;
        let corner = sheet.corner();
        let shown = ((room.0 - corner.0).max(0.0), (room.1 - corner.1).max(0.0));
        let content = sheet.content(shown);
        let offset = (
            -f32::from(self.scroll.offset().x),
            -f32::from(self.v_scroll.offset().y),
        );
        let names = |this: &Self, cx: &mut Context<Self>| this.phone_names(sheet, lanes, theme, cx);
        let pins = |this: &Self, cx: &mut Context<Self>| {
            this.phone_pins(sheet, view, content, theme, window, cx)
        };
        let (left, top) = match sheet.run {
            Run::Across => (names(self, cx), pins(self, cx)),
            Run::Down => (pins(self, cx), names(self, cx)),
        };
        let edge = p.subtle_hairline();
        let rail = div()
            .debug_selector(|| "v3-lane-rail".into())
            .w(px(corner.0))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(corner.1))
                    .flex_none()
                    .children(self.phone_corner(sheet, view, theme, cx)),
            )
            .child(
                div()
                    .id("v3-lane-rail-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_hidden()
                    .track_scroll(&self.rail_scroll)
                    .child(left.relative().w_full().h(px(content.1))),
            );
        let grid = div()
            .id("v3-timeline-scroll")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_x_hidden()
            .track_scroll(&self.scroll)
            .child(
                div()
                    .w(px(content.0))
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(top.relative().flex_none().w_full().h(px(corner.1)))
                    .child(
                        div()
                            .id("v3-timeline-vscroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_hidden()
                            .track_scroll(&self.v_scroll)
                            .child(self.phone_lanes(
                                sheet, view, lanes, content, offset, shown, arranged, theme,
                                window, cx,
                            )),
                    ),
            );
        let (body, follow) = (self.bounds.clone(), cx.weak_entity());
        let (hand, two) = (cx.weak_entity(), cx.weak_entity());
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .border_t(px(surface::HAIRLINE))
            .border_color(edge)
            .on_scroll(cx.listener(|this, e, w, cx| this.wheel(e, w, cx)))
            .child(touch::pans_sideways())
            .child(touch::pinches("v3-timeline", move |e, _, cx| {
                two.update(cx, |this, cx| this.pinched(e, cx)).ok();
            }))
            .child(rail)
            .child(grid)
            .children(self.phone_held(theme))
            .child(
                canvas(
                    move |b, window, cx| {
                        // The columns share the drawer's width and only what
                        // shows is drawn: another size draws another frame.
                        if body.replace(Some(b)).map(|b| b.size) != Some(b.size) {
                            window.defer(cx, move |_, cx| {
                                follow.update(cx, |_, cx| cx.notify()).ok();
                            });
                        }
                    },
                    move |_, _, window, _| {
                        window.on_mouse_event(move |e: &LongPressEvent, phase, _, cx| {
                            if phase == DispatchPhase::Capture && e.phase != TouchPhase::Started {
                                hand.update(cx, |this, cx| {
                                    if this.held.is_some() {
                                        this.hand(e, cx);
                                        cx.stop_propagation();
                                    }
                                })
                                .ok();
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
            .into_any_element()
    }

    /// The corner both strips leave: at the half, what the layers of the
    /// pins are called, once there is more than the one.
    fn phone_corner(
        &self,
        sheet: &Sheet,
        view: &TimelineView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if sheet.run == Run::Down || (sheet.layers < 2 && view.layer_names.is_empty()) {
            return Vec::new();
        }
        let (p, s) = (theme.palette, theme.scale);
        (0..sheet.layers)
            .map(|layer| {
                let label = Self::ruler_layer_label(view, layer, cx);
                let id = format!("v3-ruler-layer-label-{layer}");
                at(Slab {
                    left: 0.0,
                    top: model::ruler_layer_top(layer),
                    width: sheet::NAMES_ACROSS,
                    height: model::PIN_ROW,
                })
                .id(SharedString::from(id.clone()))
                .debug_selector(move || id.clone())
                .pl(px(theme.density.dock().pad_x + 2.0))
                .flex()
                .items_center()
                .type_px(s.caption - 1.0, s.line_caption)
                .text_color(p.ink(3).solid())
                .role(gpui::Role::Button)
                .aria_label(label.clone())
                .child(div().min_w_0().truncate().child(label))
                .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                    this.popup = Some(Popup::new(MenuOf::Layer(layer), e.position()));
                    cx.notify();
                }))
                .into_any_element()
            })
            .collect()
    }

    /// The lanes' names, each beside (or over) its lane: a tap opens the
    /// lane's card.
    fn phone_names(
        &self,
        sheet: &Sheet,
        lanes: &[model::Lane],
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let (p, s) = (theme.palette, theme.scale);
        let shown = self.shown_view();
        let across = sheet.run == Run::Across;
        let mut strip = div();
        for (i, lane) in lanes.iter().enumerate() {
            let slab = if across {
                Slab {
                    left: 0.0,
                    top: i as f32 * sheet.lane,
                    width: sheet::NAMES_ACROSS,
                    height: sheet.lane,
                }
            } else {
                Slab {
                    left: i as f32 * sheet.lane,
                    top: 0.0,
                    width: sheet.lane,
                    height: sheet::NAMES_DOWN,
                }
            };
            let (kind, color) = mark_of(&self.book, &lane.id);
            let id = lane.id.clone();
            let named = lane.id.clone();
            let name = div()
                .size_full()
                .flex()
                .items_center()
                .gap(px(space::S2))
                .map(|el| {
                    if across {
                        el.pl(px(theme.density.dock().pad_x + 2.0))
                            .pr(px(space::S2))
                    } else {
                        el.justify_center().px(px(space::S1))
                    }
                })
                .type_px(s.caption, s.line_caption)
                .text_color(p.ink(2).solid())
                .child(
                    sand::KindMark::new(SharedString::from(format!("v3-lane-mark-{id}")), kind)
                        .when_some(color, |mark, color| mark.color(color)),
                )
                .child(
                    // Two rows of the name and no more, whole ones.
                    div()
                        .debug_selector(move || format!("v3-lane-name-{named}"))
                        .min_w_0()
                        .max_h(px(2.0 * s.line_caption))
                        .overflow_hidden()
                        .child(dr_ui::text::wrapped(lane.title.clone())),
                );
            let rows = self.lane_card_rows_at(
                &cx.weak_entity(),
                &id,
                i > 0,
                i + 1 < lanes.len(),
                shown.clone(),
                cx,
            );
            let selector = format!("v3-lane-row-{id}");
            strip = strip.child(
                at(slab)
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector.clone())
                    .when(across, |el| {
                        el.border_t(px(surface::HAIRLINE))
                            .border_color(p.subtle_hairline())
                    })
                    .child(self.phone_card(
                        format!("v3-lane-hc-{id}"),
                        div().w(px(slab.width)).h(px(slab.height)).child(name),
                        &id,
                        lane.title.clone().into(),
                        rows,
                        cx,
                    )),
            );
        }
        strip
    }

    /// `el` with the entry's card on a tap: the same card the entry has
    /// everywhere, with the timeline's own `rows` in it.
    fn phone_card(
        &self,
        id: String,
        el: impl IntoElement,
        entry: &str,
        title: SharedString,
        rows: dr_shell::pages::CardRows,
        cx: &App,
    ) -> AnyElement {
        let (Some(ws), Ok(entry)) = (self.ws.upgrade(), entry.parse()) else {
            return el.into_any_element();
        };
        let target = Target::Entry {
            id: entry,
            module: None,
        };
        let host = PageMenuHost::of(&ws, cx);
        let body = id.clone();
        HoverCard::new(SharedString::from(id), el, move |window, cx| {
            let rows = card::body(&body, &target, &host, &rows, window, cx);
            rows.into_any_element()
        })
        .pressable(title)
        .into_any_element()
    }

    /// The pins' strip: at the half each pin's name on a slip of paper over
    /// its line, filled the name under the line at the left. A tap opens
    /// what can be done to the pin; two on the empty strip make one there.
    fn phone_pins(
        &self,
        sheet: &Sheet,
        view: &TimelineView,
        content: (f32, f32),
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let s = theme.scale;
        let across = sheet.run == Run::Across;
        let (length, _) = sheet.run.turn(content);
        let (gone, _) = self.gone_by(sheet.run);
        let (room, _) = self.sheet_room(sheet.run);
        let mut strip = div()
            .id("v3-time-ruler")
            .debug_selector(|| "v3-time-ruler".into())
            .size_full()
            .role(gpui::Role::Group)
            .aria_label(t(cx, keys::v3_timeline::RULER));
        for layer in 0..sheet.layers {
            let id = format!("v3-ruler-layer-{layer}");
            let label = Self::ruler_layer_label(view, layer, cx);
            strip = strip.child(
                at(sheet.layer(layer, length))
                    .id(SharedString::from(id.clone()))
                    .debug_selector(move || id.clone())
                    .role(gpui::Role::Group)
                    .aria_label(label)
                    .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                        if e.click_count() == 2
                            && let Some(at) = this.sheet_at(e.position())
                        {
                            this.new_pin_on_layer(at, layer, window, cx);
                        }
                    })),
            );
        }
        let held = self.held.as_ref().and_then(|held| match &held.thing {
            Thing::Pin { id, .. } if held.moved => Some(id.as_str()),
            _ => None,
        });
        for pin in view.pins.iter().filter(|pin| pin.at.is_finite()) {
            let moving = held == Some(pin.id.as_str());
            let layer = model::pin_layer(pin).min(sheet.layers - 1);
            let along = match self.pin_drag_x.filter(|_| moving) {
                Some(line) => line,
                None => sheet.along(pin.at),
            };
            let most = if across {
                PIN_ACROSS
            } else {
                PIN_ROWS as f32 * (s.line_caption - 1.0)
            };
            if along < gone - most.max(PIN_HIT) || (room > 0.0 && along > gone + room) {
                continue;
            }
            let next = view
                .pins
                .iter()
                .filter(|other| {
                    other.at.is_finite()
                        && model::pin_layer(other) == model::pin_layer(pin)
                        && other.at > pin.at
                })
                .map(|other| other.at)
                .min_by(f64::total_cmp)
                .filter(|_| !moving);
            strip = strip.child(self.phone_pin(
                sheet,
                pin,
                layer,
                along,
                sheet.pin_room(pin.at, next, most),
                moving,
                theme,
                window,
                cx,
            ));
        }
        div().child(strip)
    }

    #[allow(clippy::too_many_arguments)]
    fn phone_pin(
        &self,
        sheet: &Sheet,
        pin: &TimelinePin,
        layer: usize,
        along: f32,
        room: f32,
        moving: bool,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (p, s) = (theme.palette, theme.scale);
        let label: SharedString = pin.label.clone().into();
        let selector = format!("v3-pin-{}", pin.id);
        let strip = sheet.layer(layer, 0.0);
        let color = pin.color.as_deref().and_then(color_of);
        let ink = if moving { p.ink(1) } else { p.ink(2) };
        let slip = match sheet.run {
            Run::Across => div()
                .left(px(along))
                .top(px(strip.top))
                .h(px(strip.height))
                .min_w(px(PIN_HIT))
                .flex()
                .items_center()
                .child(
                    div()
                        .h(px(22.0))
                        .px(px(PIN_PAD))
                        .flex()
                        .items_center()
                        .gap(px(space::S1))
                        .rounded(px(FLAT))
                        .bg(p.page.solid())
                        .border(px(surface::HAIRLINE))
                        .border_color(if moving {
                            p.ink(3).solid()
                        } else {
                            p.hairline()
                        })
                        .type_px(s.caption - 1.0, s.line_caption)
                        .text_color(ink.solid())
                        .whitespace_nowrap()
                        // Whole characters, as a card's title.
                        .child(model::slice_whole_chars(
                            &label,
                            room - 2.0 * PIN_PAD,
                            px(s.caption - 1.0),
                            FontRole::Ui.font(weight::REGULAR),
                            window,
                        )),
                ),
            Run::Down => {
                let line = s.line_caption - 1.0;
                let rows = (room / line).floor().max(1.0);
                div()
                    .left(px(strip.left))
                    .top(px(along))
                    .w(px(strip.width))
                    .min_h(px(room.min(PIN_HIT)))
                    .pl(px(space::S2))
                    .pt(px(2.0))
                    .pr(px(1.0))
                    .type_px(s.caption - 1.0, line)
                    .text_color(ink.solid())
                    .child(
                        div()
                            .max_h(px(rows * line))
                            .overflow_hidden()
                            .child(dr_ui::text::wrapped(label.clone())),
                    )
            }
        };
        // The line starts at the pin; the lanes carry it on.
        let (_, width) = sheet.run.turn((strip.width, strip.height));
        let (_, start) = sheet.run.turn((strip.left, strip.top));
        let whole = Sheet::pins_width(sheet.run, sheet.layers);
        let from = match sheet.run {
            Run::Across => start + width - 4.0,
            Run::Down => start,
        };
        let (left, top) = sheet.run.turn((along, from));
        let (w, h) = sheet.run.turn((1.0, whole - from));
        let line = at(Slab {
            left,
            top,
            width: w,
            height: h,
        })
        .bg(pin_line(color, moving, theme));
        let (id, pin_at) = (pin.id.clone(), pin.at);
        let me = cx.weak_entity();
        let tapped = id.clone();
        div()
            .child(line)
            .child(
                slip.absolute()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector.clone())
                    .role(gpui::Role::Button)
                    .aria_label(label)
                    .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        this.popup = Some(Popup::new(MenuOf::Pin(tapped.clone()), e.position()));
                        cx.notify();
                    }))
                    .child(touch::on_hold(move |e, _, cx| {
                        me.update(cx, |this, cx| {
                            this.take_pin(id.clone(), layer, pin_at, e.position, cx);
                        })
                        .ok();
                    })),
            )
            .into_any_element()
    }

    /// The lanes, the pins' lines over them and the cards on them.
    #[allow(clippy::too_many_arguments)]
    fn phone_lanes(
        &self,
        sheet: &Sheet,
        view: &TimelineView,
        lanes: &[model::Lane],
        content: (f32, f32),
        offset: (f32, f32),
        shown: (f32, f32),
        arranged: u64,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = theme.palette;
        let across = sheet.run == Run::Across;
        let mut lay = div().relative().w(px(content.0)).h(px(content.1));
        for (i, lane) in lanes.iter().enumerate() {
            let (id, selector) = (lane.id.clone(), format!("v3-track-{}", lane.id));
            lay = lay.child(
                at(sheet.band(i, content))
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector.clone())
                    .bg(p.page.alpha(0.45))
                    .when(across, |el| {
                        el.border_t(px(surface::HAIRLINE))
                            .border_color(p.subtle_hairline())
                    })
                    .role(gpui::Role::Group)
                    .aria_label(dr_shell::strings::tf(
                        cx,
                        keys::v3_timeline::LANE_TRACK,
                        &[("name", &lane.title)],
                    ))
                    .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                        if e.click_count() == 2
                            && let Some(at) = this.sheet_at(e.position())
                        {
                            this.create_entry_in_lane_at(id.clone(), Some(at), cx);
                        }
                    })),
            );
        }
        let held_pin = self.held.as_ref().and_then(|held| match &held.thing {
            Thing::Pin { id, .. } if held.moved => Some(id.as_str()),
            _ => None,
        });
        for pin in view.pins.iter().filter(|pin| pin.at.is_finite()) {
            let moving = held_pin == Some(pin.id.as_str());
            let mut line = sheet.line(pin.at, content);
            if let Some(along) = self.pin_drag_x.filter(|_| moving) {
                (line.left, line.top) = sheet.run.turn((along, 0.0));
            }
            if sheet.shows(line, offset, shown) {
                let color = pin.color.as_deref().and_then(color_of);
                let selector = format!("v3-pin-guide-{}", pin.id);
                lay = lay.child(
                    at(line)
                        .debug_selector(move || selector.clone())
                        .bg(pin_line(color, moving, theme)),
                );
            }
        }
        let active = self.active_entry_id(cx);
        for (i, lane) in lanes.iter().enumerate() {
            for (n, clip) in lane.clips.iter().enumerate() {
                let span = clip.span.unwrap_or(model::DEFAULT_SPAN);
                let next = lane.clips.get(n + 1).map(|next| next.at);
                let slab = sheet.card(i, clip.at, span, next);
                if sheet.shows(slab, offset, shown) {
                    let current = active.as_deref() == Some(clip.entry.as_str());
                    let gliding = use_glide(
                        SharedString::from(format!("v3-clip-glide-{}-{}", lane.id, clip.entry)),
                        window,
                        cx,
                    );
                    let card = self.phone_clip(view, lane, clip, slab, current, theme, cx);
                    lay = lay.child(glide(gliding, arranged, card));
                }
            }
        }
        lay.children(self.phone_no_lanes(view, lanes, cx))
            .into_any_element()
    }

    /// What an empty timeline offers: the lanes hidden from it, or a first
    /// one.
    fn phone_no_lanes(
        &self,
        view: &TimelineView,
        lanes: &[model::Lane],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !lanes.is_empty() {
            return None;
        }
        let hidden = self.hidden_lane_count();
        let offer = if hidden > 0 {
            Button::new(
                "v3-empty-restore-hidden-lanes",
                dr_shell::strings::tf(
                    cx,
                    keys::v3_timeline::RESTORE_HIDDEN_LANES,
                    &[("count", &hidden)],
                ),
            )
            .icon(Icon::Rotate)
            .on_click(cx.listener(|this, _, _, cx| this.restore_hidden_lanes(cx)))
        } else if view.level.is_some() {
            Button::new("v3-add-lane", t(cx, keys::v3_timeline::NEW_LANE))
                .icon(Icon::Plus)
                .on_click(cx.listener(|this, _, _, cx| this.new_phone_lane(cx)))
        } else {
            return None;
        };
        Some(
            div()
                .absolute()
                .left(px(space::S5))
                .top(px(space::S5))
                .child(offer)
                .into_any_element(),
        )
    }

    /// One card: its title on paper, as many whole rows as it is tall. A
    /// tap opens the entry's card, a hold takes this one.
    #[allow(clippy::too_many_arguments)]
    fn phone_clip(
        &self,
        view: &TimelineView,
        lane: &model::Lane,
        clip: &dr_workspace::commands::v3::types::TimelinePlacement,
        slab: Slab,
        current: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let book = self.book.v3();
        let id = clip.entry.clone();
        let title: SharedString = book
            .and_then(|b| b.entry(&id))
            .map(|e| e.title.clone())
            .unwrap_or_default()
            .into();
        let muted = book.is_some_and(|b| b.is_resting_or_discarded(&id));
        // Where the card in the hand would land, or came from.
        let taken = match &self.dropping {
            Some(moved) => moved.entry == id && moved.lane.as_ref() == Some(&lane.id),
            None => self
                .clip_drag
                .as_ref()
                .is_some_and(|drag| drag.entry == id && drag.source_lane == lane.id),
        };
        // A preview can arrive before its hang is in the book: it is taken
        // up again once it has.
        let can_move = self.can_edit_placement(&lane.id, &id);
        let selector = format!("v3-clip-{}-{id}", lane.id);
        let about = book
            .filter(|_| clip_rows(slab, theme) >= ABOUT_ROWS)
            .and_then(|b| model::entry_summary(b, &id));
        let face = clip_face(title.clone(), about, slab, current, theme)
            .debug_selector(move || selector.clone());
        let rows = self.clip_card_rows_for(&cx.weak_entity(), &lane.id, &id, can_move, cx);
        let card = self.phone_card(
            format!("v3-clip-hc-{}-{id}", lane.id),
            face,
            &id,
            title.clone(),
            rows,
            cx,
        );
        let drag = self.page_host().filter(|_| can_move).map(|page| {
            let mut drag = EntryDrag::new(page, id.clone(), title.to_string())
                .with_timeline_clip(view.id.clone(), lane.id.clone());
            drag.span = clip.span;
            drag
        });
        let (me, lane_id) = (cx.weak_entity(), lane.id.clone());
        let color = theme.palette.ink(1);
        at(slab)
            .id(SharedString::from(format!("v3-placement-{}-{id}", lane.id)))
            .when(taken, |el| el.opacity(0.25))
            .when(!taken && muted, |el| el.opacity(0.55))
            // Two taps on a card are not two on the lane under it.
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(card)
            .when_some(drag, |el, drag| {
                el.child(touch::on_hold(move |e, _, cx| {
                    me.update(cx, |this, cx| {
                        this.take_card(drag.clone(), lane_id.clone(), slab, e.position, color, cx);
                    })
                    .ok();
                }))
            })
            .into_any_element()
    }

    /// The card in the hand, over everything.
    fn phone_held(&self, theme: &Theme) -> Option<AnyElement> {
        let (drag, body) = (self.clip_drag.as_ref()?, self.bounds.get()?);
        let run = self.sheet?.run;
        let (x, y) = run.turn((drag.spring.x, drag.spring.y));
        let slab = Slab {
            left: x - f32::from(body.origin.x),
            top: y - f32::from(body.origin.y),
            width: drag.width,
            height: drag.height,
        };
        Some(
            at(slab)
                .debug_selector(|| "v3-drag-slab".into())
                .rounded(px(FLAT))
                .shadow(float_shadow(theme.palette))
                .child(clip_face(drag.title.clone(), None, slab, true, theme))
                .into_any_element(),
        )
    }
}

/// A pin's line: its own colour if the author gave it one, and heavier while
/// a finger has it.
fn pin_line(color: Option<Rgb>, moving: bool, theme: &Theme) -> Hsla {
    match (moving, color) {
        (true, _) => theme.palette.ink(2).solid(),
        (false, Some(color)) => color.alpha(PIN_GUIDE_ALPHA),
        (false, None) => theme.palette.ink(5).solid(),
    }
}

/// A card's face: paper, its title in whole rows and whole characters, none
/// where not one fits. With room for more, what the entry is about goes
/// under it.
fn clip_face(
    title: SharedString,
    about: Option<String>,
    slab: Slab,
    ringed: bool,
    theme: &Theme,
) -> Div {
    let (p, s) = (theme.palette, theme.scale);
    let pad_x = if slab.width < 44.0 { 2.0 } else { 5.0 };
    let pad_y = if slab.height < 40.0 { 2.0 } else { 4.0 };
    let rows = clip_rows(slab, theme);
    let fits = slab.width >= s.caption + 2.0 * pad_x && slab.height >= s.line_caption;
    div()
        .w(px(slab.width))
        .h(px(slab.height))
        .rounded(px(FLAT))
        .bg(p.page.solid())
        .border(px(1.0))
        .border_color(if ringed {
            p.ink(3).solid()
        } else if p.dark {
            // Paper and lane are nearly one tone in the dark.
            p.hairline()
        } else {
            p.page.solid()
        })
        .when(fits, |el| el.px(px(pad_x)).py(px(pad_y)))
        .overflow_hidden()
        .type_px(s.caption, s.line_caption)
        .text_color(p.ink(1).solid())
        .children(fits.then(|| {
            div()
                .max_h(px(rows * s.line_caption))
                .overflow_hidden()
                .child(dr_ui::text::wrapped(title))
                .children(about.map(|about| {
                    div()
                        .text_color(p.ink(3).solid())
                        .child(dr_ui::text::wrapped(about))
                }))
        }))
}

/// How many whole rows of a card's words `slab` is tall enough for.
fn clip_rows(slab: Slab, theme: &Theme) -> f32 {
    let pad = if slab.height < 40.0 { 3.0 } else { 5.0 };
    ((slab.height - 2.0 * pad) / theme.scale.line_caption)
        .floor()
        .max(1.0)
}
