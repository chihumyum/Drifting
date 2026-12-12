//! The gallery's seven pages.

use std::rc::Rc;

use gpui::{
    AnyElement, Context, Div, ElementId, Focusable as _, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, canvas, div,
    prelude::FluentBuilder as _, px,
};

use dr_ui::{
    Theme, charts,
    components::{
        AddMark, BarHeader, Button, CardAction, CardBody, Choice, Choices, ColorSwatch, Dialog,
        DockMark, DockTab, EmptyState, HoverCard, IconButton, InlineEdit, Leaf, LeafDay, Loading,
        Menu, MenuItem, MenuWidth, Mount, NotificationPill, NumberField, PanelIconButton, Pill,
        PillGroup, Progress, Range, RowIcon, SandCell, ScopeToggle, Seal, SectionHeader, Segmented,
        Select, SheetPlacement, Switch, TabDock, Ticks, Traced, docked_sheet_wrap,
        floating_sheet_area, overlay,
        paper::{flat_surface, slip_card},
        scroll_y, side_sheet_frame, side_sheet_header, with_side_sheet,
    },
    fonts::{self, Role, weight},
    glass::{self, Ground, Held, Kind, Mode, Spec, Tone},
    sand::{self, Icon, KindMark, Readout},
    style::DrStyled,
    tokens::{Easing, Rgb, Story, glass as g, motion, radius, space, surface},
    transitions::PageTurn,
};

use crate::Gallery;

fn col() -> Div {
    div().flex().flex_col()
}

fn row() -> Div {
    div().flex().flex_row().items_center()
}

/// A tiny faint label (state names, token names).
fn tag(text: impl Into<SharedString>, t: &Theme) -> impl IntoElement {
    div()
        .font_role(Role::Index)
        .type_px(t.scale.caption - 2.0, t.scale.line_caption - 2.0)
        .text_color(t.palette.ink(4).solid())
        .child(text.into())
}

/// A sheet of paper: the page colour, its edge and fall.
fn paper(t: &Theme) -> Div {
    let p = t.palette;
    div()
        .bg(p.page.solid())
        .rounded(px(radius::SM))
        .shadow(vec![
            gpui::BoxShadow {
                color: p.shadow_ink.alpha(p.page_shadow.0),
                offset: gpui::point(px(0.0), px(1.0)),
                blur_radius: px(0.0),
                spread_radius: px(0.0),
                inset: false,
            },
            gpui::BoxShadow {
                color: p.shadow_ink.alpha(p.page_shadow.1),
                offset: gpui::point(px(0.0), px(5.0)),
                blur_radius: px(15.0),
                spread_radius: px(-15.0),
                inset: false,
            },
        ])
}

const PROSE: [&str; 3] = [
    "灯转到第九圈，海面上那点光还在。林岚把信纸叠回信封，又抽出来，借着灯的扫光把背面那行铅笔字看了一遍。",
    "守塔人上楼来添油，看见她坐在窗边，便把油壶放在门口，没有进来。他说码头那边的雾要到后半夜才散。",
    "她把窗推开一点，冷风灌进来，信纸在桌上翻了个面。背面最后一个字她先前没认出，这会儿看清了。",
];

// ── 令牌 ────────────────────────────────────────────────────────────────

pub fn tokens(
    _g: &mut Gallery,
    window: &mut Window,
    cx: &mut Context<Gallery>,
) -> impl IntoElement {
    let t = Theme::of(window, cx);
    let p = t.palette;
    let s = t.scale;
    let swatch = |c: Rgb, name: &'static str| {
        col()
            .gap(px(4.0))
            .child(
                div()
                    .size(px(38.0))
                    .rounded(px(radius::SM))
                    .bg(c.solid())
                    .border(px(surface::HAIRLINE))
                    .border_color(p.hairline()),
            )
            .child(tag(name, &t))
    };
    let surfaces = col()
        .gap(px(6.0))
        .child(tag("surfaces & semantic", &t))
        .child(
            row()
                .gap(px(10.0))
                .child(swatch(p.desk, "desk"))
                .child(swatch(p.paper, "paper"))
                .child(swatch(p.page, "page"))
                .child(swatch(p.glass_clear, "glass"))
                .child(div().w(px(6.0)))
                .child(swatch(p.accent, "accent"))
                .child(swatch(p.comment, "comment"))
                .child(swatch(p.warning, "warning"))
                .child(swatch(p.success, "success"))
                .child(swatch(p.danger, "danger")),
        );
    let inks = col()
        .gap(px(6.0))
        .child(tag("ink 1–6", &t))
        .child(row().gap(px(10.0)).children((1..=6).map(|n| {
            swatch(
                p.ink(n),
                ["ink-1", "ink-2", "ink-3", "ink-4", "ink-5", "ink-6"][n - 1],
            )
        })));
    let stories =
        col()
            .gap(px(6.0))
            .child(tag("story 1–6", &t))
            .child(
                row()
                    .gap(px(10.0))
                    .children(Story::ALL.iter().enumerate().map(|(i, st)| {
                        swatch(
                            p.story(*st),
                            [
                                "story-1", "story-2", "story-3", "story-4", "story-5", "story-6",
                            ][i],
                        )
                    })),
            );
    let wash_chip = |name: &'static str, color: gpui::Hsla, label_ink: Rgb| {
        div()
            .w(px(154.0))
            .h(px(32.0))
            .rounded(px(radius::SM))
            .bg(p.paper.solid())
            .border(px(surface::HAIRLINE))
            .border_color(p.subtle_hairline())
            .overflow_hidden()
            .child(
                div()
                    .size_full()
                    .bg(color)
                    .px(px(space::S2))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(space::S1))
                    .child(
                        div()
                            .font_role(Role::Index)
                            .type_px(s.micro, s.line_micro)
                            .text_color(label_ink.solid())
                            .child(name),
                    )
                    .child(
                        div()
                            .flex_none()
                            .font_role(Role::Index)
                            .tabular_nums()
                            .type_px(s.micro, s.line_micro)
                            .text_color(p.ink(3).solid())
                            .child(format!("{:.0}%", color.a * 100.0)),
                    ),
            )
    };
    let washes = col()
        .gap(px(6.0))
        .child(tag("washes (dark-calibrated)", &t))
        .child(
            row()
                .gap(px(8.0))
                .child(wash_chip("wash_subtle", p.wash_subtle(), p.ink(2)))
                .child(wash_chip("wash_hover", p.wash_hover(), p.ink(2)))
                .child(wash_chip("wash_active", p.wash_active(), p.ink(1)))
                .child(wash_chip("wash_accent", p.wash_accent(), p.accent)),
        )
        .child(
            row()
                .gap(px(8.0))
                .child(wash_chip(
                    "wash_accent_strong",
                    p.wash_accent_strong(),
                    p.accent,
                ))
                .child(wash_chip("wash_danger", p.wash_danger(), p.danger))
                .child(wash_chip("wash_warning", p.wash_warning(), p.warning))
                .child(wash_chip("wash_success", p.wash_success(), p.success)),
        );
    let radii = col().gap(px(6.0)).child(tag("radius", &t)).child(
        row().gap(px(10.0)).children(
            [
                (radius::XS, "XS 1"),
                (radius::SM, "SM 2"),
                (radius::MD, "MD 3"),
                (radius::MENU_ROW, "ROW 4"),
                (radius::SHEET, "SH 16"),
            ]
            .map(|(r, name)| {
                col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .size(px(36.0))
                            .rounded(px(r))
                            .border(px(surface::INDICATOR))
                            .border_color(p.ink(4).solid()),
                    )
                    .child(tag(name, &t))
            }),
        ),
    );
    let borders = col()
        .gap(px(6.0))
        .child(tag("surface::HAIRLINE vs INDICATOR", &t))
        .child(
            row()
                .gap(px(10.0))
                .child(
                    div()
                        .w(px(158.0))
                        .h(px(42.0))
                        .px(px(space::S4))
                        .rounded(px(radius::SM))
                        .bg(p.paper.solid())
                        .border(px(surface::HAIRLINE))
                        .border_color(p.hairline())
                        .flex()
                        .flex_col()
                        .justify_center()
                        .gap(px(5.0))
                        .child(tag(format!("HAIRLINE {}px", surface::HAIRLINE), &t))
                        .child(div().w_full().h(px(surface::HAIRLINE)).bg(p.hairline())),
                )
                .child(
                    div()
                        .w(px(158.0))
                        .h(px(42.0))
                        .px(px(space::S4))
                        .rounded(px(radius::SM))
                        .bg(p.paper.solid())
                        .border(px(surface::INDICATOR))
                        .border_color(p.accent.solid())
                        .flex()
                        .flex_col()
                        .justify_center()
                        .gap(px(5.0))
                        .child(tag(format!("INDICATOR {}px", surface::INDICATOR), &t))
                        .child(
                            div()
                                .w_full()
                                .h(px(surface::INDICATOR))
                                .bg(p.accent.solid()),
                        ),
                ),
        );
    let curve = |easing: Option<Easing>, name: &'static str| {
        let color = p.ink(2);
        let axis = p.hairline();
        col()
            .gap(px(4.0))
            .child(
                div().size(px(66.0)).child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            window.paint_quad(gpui::outline(
                                bounds,
                                axis,
                                gpui::BorderStyle::Solid,
                            ));
                            let w = f32::from(bounds.size.width);
                            let h = f32::from(bounds.size.height);
                            for i in 0..=48 {
                                let x = i as f32 / 48.0;
                                let y = match easing {
                                    Some(e) => e.at(x),
                                    None => motion::spring_progress(
                                        x * motion::SPRING_DURATION.as_secs_f32(),
                                    ),
                                };
                                let at = bounds.origin
                                    + gpui::point(px(x * w - 1.0), px((1.0 - y) * h - 1.0));
                                window.paint_quad(
                                    gpui::fill(
                                        gpui::Bounds::new(at, gpui::size(px(2.0), px(2.0))),
                                        color.solid(),
                                    )
                                    .corner_radii(px(1.0)),
                                );
                            }
                        },
                    )
                    .size_full(),
                ),
            )
            .child(tag(name, &t))
    };
    let curves = col().gap(px(6.0)).child(tag("motion", &t)).child(
        row()
            .gap(px(18.0))
            .child(curve(Some(motion::STRUCTURAL.easing), "structural 420"))
            .child(curve(Some(motion::PUSH.easing), "push 265"))
            .child(curve(Some(motion::PAGE_BLEND.easing), "page 180"))
            .child(curve(Some(motion::DOCK_PILL.easing), "dock 340"))
            .child(curve(None, "spring 520")),
    );
    let sample = "漂流 Drifting 1942";
    let face = |role: Role,
                w: gpui::FontWeight,
                size: f32,
                name: &'static str,
                text: &'static str,
                tnum: bool| {
        row()
            .gap(px(14.0))
            .child(div().w(px(164.0)).child(tag(name, &t)))
            .child(
                div()
                    .font_role(role)
                    .weight(w)
                    .when(tnum, DrStyled::tabular_nums)
                    .type_px(size, size * 1.45)
                    .text_color(p.ink(1).solid())
                    .child(text),
            )
    };
    let faces = col()
        .gap(px(5.0))
        .child(tag("typefaces & roles", &t))
        .child(face(
            Role::Ui,
            weight::REGULAR,
            s.body,
            "sans 400 · Ui",
            sample,
            false,
        ))
        .child(face(
            Role::Ui,
            weight::MEDIUM,
            s.body,
            "sans 500 · Ui",
            sample,
            false,
        ))
        .child(face(
            Role::Ui,
            weight::SEMIBOLD,
            s.body,
            "sans 600 · Ui",
            sample,
            false,
        ))
        .child(face(
            Role::Structure,
            weight::REGULAR,
            s.heading + 2.0,
            "serif 400 · Structure",
            sample,
            false,
        ))
        .child(face(
            Role::Structure,
            weight::BOLD,
            s.heading + 2.0,
            "serif 700 · Structure Bold",
            sample,
            false,
        ))
        .child(face(
            Role::Prose,
            weight::BOLD,
            s.heading + 2.0,
            "serif 700 · Prose",
            sample,
            false,
        ))
        .child(face(
            Role::Index,
            weight::REGULAR,
            s.secondary,
            "sans tnum · Index",
            "01,234 / 88,900 · 1942",
            true,
        ))
        .child(face(
            Role::Code,
            weight::REGULAR,
            s.secondary,
            "mono 400 · Code",
            "⌘⇧K  #6a7da0  v5.rs",
            false,
        ));
    let scale = col()
        .gap(px(3.0))
        .child(tag("TypeScale (7 steps)", &t))
        .children(
            [
                (s.title, s.line_title, "title"),
                (s.heading, s.heading * 1.4, "heading"),
                (s.emphasis, s.line_body, "emphasis"),
                (s.body, s.line_body, "body"),
                (s.secondary, s.line_body, "secondary"),
                (s.caption, s.line_caption, "caption"),
                (s.micro, s.line_micro, "micro"),
            ]
            .map(|(size, line, name)| {
                row()
                    .gap(px(14.0))
                    .child(
                        div()
                            .w(px(164.0))
                            .font_role(Role::Index)
                            .tabular_nums()
                            .type_px(s.micro, s.line_micro)
                            .text_color(p.ink(4).solid())
                            .child(format!("{name} {size:.0}/{line:.0}")),
                    )
                    .child(
                        div()
                            .type_px(size, line)
                            .text_color(p.ink(2).solid())
                            .child("守塔人上楼来添油 Drifting"),
                    )
            }),
        );
    let col_sp = t.density.column();
    let rail_sp = t.density.rail();
    let dock_sp = t.density.dock();
    let page_sp = t.density.page();
    let density_readout = flat_surface(
        p.paper,
        div()
            .px(px(space::S5))
            .py(px(space::S3))
            .rounded(px(radius::SM))
            .border(px(surface::HAIRLINE))
            .border_color(p.hairline())
            .flex()
            .flex_col()
            .gap(px(space::S1))
            .child(tag(
                format!("density · {}", t.density.value()),
                &t,
            ))
            .child(
                div()
                    .font_role(Role::Index)
                    .tabular_nums()
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.ink(2).solid())
                    .child(format!(
                        "col row {:.0}  ·  rail pad {:.0}/{:.0}  ·  dock head {:.0}  ·  page row {:.0}",
                        col_sp.row(&s),
                        rail_sp.pad_x,
                        rail_sp.card_gap,
                        dock_sp.head_height,
                        page_sp.row_pad_y,
                    )),
            ),
    );
    let _ = fonts::SANS;
    scroll_y("tokens")
        .size_full()
        .px(px(space::S10))
        .py(px(space::S9))
        .flex()
        .flex_row()
        .gap(px(36.0))
        .child(
            col()
                .gap(px(18.0))
                .child(surfaces)
                .child(row().gap(px(24.0)).child(inks).child(stories))
                .child(washes)
                .child(
                    row()
                        .gap(px(24.0))
                        .items_start()
                        .child(radii)
                        .child(borders),
                )
                .child(curves),
        )
        .child(
            col()
                .flex_1()
                .min_w_0()
                .gap(px(20.0))
                .child(faces)
                .child(scale)
                .child(density_readout),
        )
}

// ── 控件 ────────────────────────────────────────────────────────────────

/// The editor's four numbers as the settings show them: a slider and the
/// number beside it, then the same pair disabled.
fn numbers(g: &Gallery, t: &Theme, cx: &mut Context<Gallery>) -> impl IntoElement {
    let p = t.palette;
    let specs: [(&str, f64, f64, f64, u32, &str); 4] = [
        ("字号", 12.0, 28.0, 1.0, 0, "px"),
        ("行距", 1.0, 2.0, 0.02, 2, ""),
        ("段间距", 0.0, 2.5, 0.05, 2, "em"),
        ("纸张宽度", 480.0, 1280.0, 10.0, 0, "px"),
    ];
    let e = cx.entity();
    let line = |name: &'static str| {
        row().gap(px(14.0)).child(
            div()
                .w(px(64.0))
                .type_px(t.scale.secondary, t.scale.line_body)
                .text_color(p.ink(2).solid())
                .child(name),
        )
    };
    let mut list = col().gap(px(12.0));
    for (i, (name, min, max, step, decimals, unit)) in specs.iter().copied().enumerate() {
        let value = g.numbers[i];
        let (e1, e2) = (e.clone(), e.clone());
        list = list.child(
            line(name)
                .child(
                    Range::new(
                        ElementId::Name(format!("range-{i}").into()),
                        value,
                        min,
                        max,
                    )
                    .step(step)
                    .label(name)
                    .on_change(move |v, _, cx| {
                        e1.update(cx, |g, cx| {
                            g.numbers[i] = v;
                            cx.notify();
                        })
                    }),
                )
                .child(
                    NumberField::new(
                        ElementId::Name(format!("number-{i}").into()),
                        value,
                        min,
                        max,
                    )
                    .decimals(decimals)
                    .unit(unit)
                    .label(name)
                    .on_change(move |v, _, cx| {
                        e2.update(cx, |g, cx| {
                            g.numbers[i] = v;
                            cx.notify();
                        })
                    }),
                ),
        );
    }
    list.child(
        line("自动保存")
            .child(
                Range::new("range-off", 30.0, 5.0, 120.0)
                    .step(5.0)
                    .disabled(true),
            )
            .child(
                NumberField::new("number-off", 30.0, 5.0, 120.0)
                    .unit("s")
                    .disabled(true),
            ),
    )
}

fn held_strip(t: &Theme, window: &mut Window, cx: &mut Context<Gallery>) -> impl IntoElement {
    let p = t.palette;
    let names = ["静止", "悬停", "按下", "选中"];
    let mut grid = col().gap(px(14.0));
    for (k, held) in Held::ALL.iter().enumerate() {
        let flow = 37.0;
        let mut line = row()
            .gap(px(10.0))
            .child(div().w(px(36.0)).child(tag(names[k], t)));
        for tone in [Tone::Clear, Tone::Story(Story::S2)] {
            let round = glass::GlassState::held(Kind::Hidden, Mode::default(), *held, flow);
            let pill = glass::GlassState::held(Kind::Rest, Mode::default(), *held, flow);
            let card = glass::GlassState::held(Kind::Rest, Mode::default(), *held, flow);
            line = line
                .child(
                    div()
                        .relative()
                        .size(px(g::ROUND))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(glass::held_layer(
                            round,
                            Spec::new(tone, g::ROUND / 2.0),
                            *t,
                        ))
                        .child(sand::icon(Icon::Comment, g::ROUND_ICON, p.ink(3).solid())),
                )
                .child(
                    div()
                        .relative()
                        .h(px(g::PILL_HEIGHT))
                        .px(px(10.0))
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(glass::held_layer(
                            pill,
                            Spec::new(tone, g::PILL_HEIGHT / 2.0).origin(glass::SAMPLE_ORIGINS[2]),
                            *t,
                        ))
                        .child(
                            KindMark::new(
                                ElementId::Name(format!("held-mark-{k}-{tone:?}").into()),
                                sand::Kind::Chapter(2),
                            )
                            .color(tone.rgb(p)),
                        )
                        .child("第三章"),
                )
                .child(
                    div()
                        .relative()
                        .w(px(96.0))
                        .h(px(36.0))
                        .px(px(10.0))
                        .flex()
                        .items_center()
                        .text_color(p.ink(3).solid())
                        .child(glass::held_layer(
                            card,
                            Spec::new(tone, radius::SM).origin(glass::SAMPLE_ORIGINS[0]),
                            *t,
                        ))
                        .child("卡片"),
                );
        }
        grid = grid.child(line);
    }
    let _ = (window, cx);
    grid
}

pub fn controls(
    g: &mut Gallery,
    window: &mut Window,
    cx: &mut Context<Gallery>,
) -> impl IntoElement {
    let t = Theme::of(window, cx);
    let p = t.palette;
    let e = cx.entity();
    let buttons = row()
        .gap(px(10.0))
        .child(Button::new("b-primary", "发送").primary().icon(Icon::Lift))
        .child(Button::new("b-secondary", "本会话允许"))
        .child(
            Button::new("b-danger", "移到最近删除")
                .danger()
                .icon(Icon::Trash),
        )
        .child(Button::new("b-text", "查看原始参数").text())
        .child(Button::new("b-busy", "导出").busy(g.loaders))
        .child(Button::new("b-off", "继续").primary().disabled(true));
    let small = row()
        .gap(px(10.0))
        .child(Button::new("b-sm-1", "恢复").small().icon(Icon::Rotate))
        .child(Button::new("b-sm-2", "删除").small().danger());
    let rounds = row()
        .gap(px(10.0))
        .child(IconButton::new("i-plus", Icon::Plus))
        .child(IconButton::new("i-search", Icon::Search))
        .child(IconButton::new("i-lock", Icon::LockShut).selected(true))
        .child(IconButton::new("i-send", Icon::Lift).tone(Tone::Accent))
        .child(IconButton::new("i-off", Icon::Split).disabled(true));
    // The paper's toolbar: a long pill of round buttons floating on the page.
    let tray = glass::glass_box(
        "tray",
        Kind::Surface,
        Mode::default(),
        false,
        Spec::new(Tone::Clear, (g::PILL_HEIGHT + 2.0 * g::TRAY_PADDING) / 2.0)
            .origin(glass::SAMPLE_ORIGINS[0])
            .rim(12.0)
            .filled(p.page),
        window,
        cx,
    )
    .flex()
    .flex_row()
    .gap(px(2.0))
    .p(px(g::TRAY_PADDING))
    .rounded_full()
    .bg(p.page.solid())
    .children(
        [
            Icon::FmtBold,
            Icon::Comment,
            Icon::Search,
            Icon::More,
            Icon::Split,
        ]
        .iter()
        .enumerate()
        .map(|(i, icon)| {
            IconButton::new(ElementId::Name(format!("tray-{i}").into()), *icon)
                .in_tray()
                .selected(i == 0)
        }),
    );
    let sheet = glass::surface(
        Ground::flat(p.page),
        paper(&t)
            .w(px(460.0))
            .p(px(20.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                row()
                    .gap(px(10.0))
                    .child(IconButton::new("i-float", Icon::MoonLeft).floating())
                    .child(tray),
            )
            .child(
                div()
                    .font_role(Role::Prose)
                    .type_px(17.0, 30.0)
                    .text_color(p.ink(1).solid())
                    .child(PROSE[0]),
            ),
    );
    let (s0, s1, scope) = (g.switches[0], g.switches[1], g.scope);
    let (e1, e2, e3) = (e.clone(), e.clone(), e.clone());
    let toggles = row()
        .gap(px(14.0))
        .child(Switch::new("sw-0", s0).on_change(move |on, _, cx| {
            e1.update(cx, |g, cx| {
                g.switches[0] = on;
                cx.notify();
            })
        }))
        .child(Switch::new("sw-1", s1).on_change(move |on, _, cx| {
            e2.update(cx, |g, cx| {
                g.switches[1] = on;
                cx.notify();
            })
        }))
        .child(Switch::new("sw-2", true).disabled(true))
        .child(
            ScopeToggle::new("scope", "当前", scope).on_change(move |on, _, cx| {
                e3.update(cx, |g, cx| {
                    g.scope = on;
                    cx.notify();
                })
            }),
        )
        .child(ScopeToggle::new("scope-off", "当前", false).disabled(true));
    let es = e.clone();
    let segmented =
        Segmented::new("seg", ["全部", "批注", "TODO"], g.segment).on_change(move |i, _, cx| {
            es.update(cx, |g, cx| {
                g.segment = i;
                cx.notify();
            })
        });
    let ep = e.clone();
    let pills = PillGroup::new(
        "pills",
        vec![
            Pill::new("第一章").mark(sand::Kind::Chapter(0), Some(p.story(Story::S1))),
            Pill::new("第二章").mark(sand::Kind::Chapter(3), Some(p.story(Story::S2))),
            Pill::new("林岚").mark(sand::Kind::Element, Some(p.story(Story::S3))),
            Pill::new("北岸").mark(sand::Kind::Storyline, Some(p.story(Story::S4))),
            Pill::new("全书").mark(sand::Kind::All, None),
        ],
        g.pill,
    )
    .on_change(move |i, _, cx| {
        ep.update(cx, |g, cx| {
            g.pill = i;
            cx.notify();
        })
    });
    let ec = e.clone();
    let select = Select::new(
        "select",
        vec![
            Choice::new(
                RowIcon::Mark(sand::Kind::Storyline, Some(p.story(Story::S1))),
                "主线",
            ),
            Choice::new(
                RowIcon::Mark(sand::Kind::Storyline, Some(p.story(Story::S2))),
                "北岸",
            ),
            Choice::new(
                RowIcon::Mark(sand::Kind::Storyline, Some(p.story(Story::S3))),
                "旧码头",
            ),
            Choice::new(
                RowIcon::Mark(sand::Kind::Storyline, Some(p.story(Story::S5))),
                "第七圈",
            ),
            Choice::new(
                RowIcon::Mark(sand::Kind::Storyline, Some(p.story(Story::S6))),
                "雾港",
            ),
        ],
        g.choice,
    )
    .force_open(g.hold_open)
    .on_change(move |i, _, cx| {
        ec.update(cx, |g, cx| {
            g.choice = i;
            cx.notify();
        })
    });
    let fields = col()
        .gap(px(10.0))
        .w(px(320.0))
        .child(g.title.clone())
        .child(g.search.clone())
        .child(g.locked.clone());
    div()
        .size_full()
        .p(px(32.0))
        .flex()
        .flex_row()
        .gap(px(48.0))
        .child(
            col()
                .gap(px(22.0))
                .child(buttons)
                .child(small)
                .child(rounds)
                .child(sheet)
                .child(toggles)
                .child(row().gap(px(24.0)).child(segmented).child(pills))
                .child(
                    row()
                        .gap(px(24.0))
                        .items_start()
                        .child(fields)
                        .child(select),
                ),
        )
        .child(
            col()
                .gap(px(44.0))
                .child(held_strip(&t, window, cx))
                .child(numbers(g, &t, cx)),
        )
}

// ── 输入 ────────────────────────────────────────────────────────────────

/// The book card's trash on the inputs page (the capture rests the pointer
/// on it): the card is pinned 32px from the page's bottom left.
#[cfg(feature = "capture")]
pub const INPUTS_TRASH: (f32, f32) = (266.0, crate::WINDOW_H - 32.0 - CARD_H + 26.0);
const CARD_W: f32 = 260.0;
const CARD_H: f32 = 88.0;

pub fn inputs(g: &mut Gallery, window: &mut Window, cx: &mut Context<Gallery>) -> impl IntoElement {
    let t = Theme::of(window, cx);
    let p = t.palette;
    // Project Home's head: the book's title edited where it stands, its
    // introduction under it, both in the page's own type.
    let home = glass::surface(
        Ground::flat(p.page),
        paper(&t)
            .w(px(560.0))
            .px(px(40.0))
            .py(px(36.0))
            .flex()
            .flex_col()
            .gap(px(18.0))
            .child(
                div()
                    .font_role(Role::Prose)
                    .type_px(34.0, 44.0)
                    .text_color(p.ink(1).solid())
                    .child(g.book_title.clone()),
            )
            .child(
                div()
                    .font_role(Role::Prose)
                    .type_px(15.0, 26.0)
                    .text_color(p.ink(2).solid())
                    .child(g.intro.clone()),
            ),
    );
    // A chapter's head: a title that wraps, an empty synopsis, the rule
    // and the first paragraph.
    let chapter = glass::surface(
        Ground::flat(p.page),
        paper(&t)
            .w(px(560.0))
            .px(px(40.0))
            .py(px(36.0))
            .flex()
            .flex_col()
            .child(
                div()
                    .mb(px(10.0))
                    .font_role(Role::Prose)
                    .type_px(42.0, 54.0)
                    .text_color(p.ink(1).solid())
                    .child(g.chapter_title.clone()),
            )
            .child(
                div()
                    .mb(px(28.0))
                    .font_role(Role::Prose)
                    .type_px(15.5, 26.0)
                    .text_color(p.ink(3).solid())
                    .child(g.synopsis.clone()),
            )
            .child(div().mb(px(28.0)).h(px(1.0)).bg(p.rule.solid()))
            .child(
                div()
                    .font_role(Role::Prose)
                    .type_px(17.0, 30.0)
                    .text_color(p.ink(1).solid())
                    .child(PROSE[0]),
            ),
    );
    // A book card's corner: its edit and its trash, which turns the
    // danger's colour under the pointer.
    let card = paper(&t)
        .absolute()
        .left(px(32.0))
        .bottom(px(32.0))
        .w(px(CARD_W))
        .h(px(CARD_H))
        .p(px(14.0))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            row()
                .items_start()
                .justify_between()
                .child(
                    div()
                        .font_role(Role::Prose)
                        .type_px(17.0, 24.0)
                        .text_color(p.ink(1).solid())
                        .child("雾港纪事"),
                )
                .child(
                    row()
                        .child(PanelIconButton::new("card-edit", Icon::Edit))
                        .child(PanelIconButton::new("card-trash", Icon::Trash).danger()),
                ),
        )
        .child(
            div()
                .font_role(Role::Index)
                .type_px(t.scale.caption, t.scale.line_caption)
                .text_color(p.ink(3).solid())
                .child("32,418 字 · 3 天前"),
        );
    div()
        .relative()
        .size_full()
        .p(px(32.0))
        .flex()
        .flex_row()
        .items_start()
        .gap(px(40.0))
        .child(
            col()
                .gap(px(28.0))
                .child(home)
                .child(div().w(px(560.0)).child(g.summary.clone())),
        )
        .child(col().gap(px(28.0)).child(chapter).child(swatches(&t)))
        .child(card)
}

/// Colour swatches: a storyline's dash, a category's corner, a colour with
/// its value written beside it.
fn swatches(t: &Theme) -> impl IntoElement {
    let p = t.palette;
    row()
        .gap(px(20.0))
        .items_center()
        .child(ColorSwatch::new("swatch-storyline", p.story(Story::S2)).mark(sand::Kind::Storyline))
        .child(ColorSwatch::new("swatch-category", p.story(Story::S4)).mark(sand::Kind::Category))
        .child(ColorSwatch::new("swatch-accent", p.accent).show_value())
}

// ── 浮层 ────────────────────────────────────────────────────────────────

fn menu_240(t: &Theme) -> Menu {
    Menu::new("menu-240")
        .item(MenuItem::new("m-copy", Icon::Copy, "复制"))
        .item(MenuItem::new("m-move", Icon::ArrowOut, "移到另一章"))
        .item(MenuItem::new(
            "m-drift",
            RowIcon::Mark(sand::Kind::Drift { loose: false }, None),
            "新建构想",
        ))
        .separator(t)
        .section("写作状态", t)
        .item(MenuItem::new("m-draft", Icon::BrushLifted, "草稿").checked(true))
        .item(MenuItem::new("m-done", Icon::BrushLaid, "完成").current(true))
        .separator(t)
        .item(MenuItem::new("m-trash", Icon::Trash, "删除").danger())
}

fn menu_320(t: &Theme) -> Menu {
    let p = t.palette;
    Menu::new("menu-320")
        .width(MenuWidth::Wide)
        .item(
            MenuItem::new(
                "w-ch",
                RowIcon::Mark(sand::Kind::Chapter(1), Some(p.story(Story::S2))),
                "转换为章节",
            )
            .trailing("⌘⇧C"),
        )
        .item(MenuItem::new(
            "w-el",
            RowIcon::Mark(sand::Kind::Element, Some(p.story(Story::S3))),
            "转换为要素",
        ))
        .item(MenuItem::new(
            "w-cat",
            RowIcon::Mark(sand::Kind::Category, Some(p.story(Story::S5))),
            "更改类目",
        ))
        .item(
            MenuItem::new(
                "w-mat",
                RowIcon::Mark(sand::Kind::Material, None),
                "移到素材夹",
            )
            .trailing("3"),
        )
}

fn card(t: &Theme) -> AnyElement {
    let p = t.palette;
    CardBody::new("card-lin", "林岚")
        .mark(sand::Kind::Element, Some(p.story(Story::S1)))
        .count("2,431")
        .meta(
            row()
                .gap(px(4.0))
                .child(
                    KindMark::new("card-meta-mark", sand::Kind::Storyline)
                        .color(p.story(Story::S2)),
                )
                .child("北岸"),
        )
        .meta(
            row()
                .gap(px(4.0))
                .child(
                    KindMark::new("card-meta-cat", sand::Kind::Category).color(p.story(Story::S1)),
                )
                .child("人物"),
        )
        .summary("守塔人的女儿，从北边回到旧港。随身带着父亲留下的三封信。")
        .section(vec![
            CardAction::new("ca-open", Icon::ArrowOut, "打开").into_any_element(),
            CardAction::new("ca-locate", Icon::Locate, "在全书里定位").into_any_element(),
            CardAction::new("ca-group", Icon::Folder, "更改分组").into_any_element(),
        ])
        .section(vec![
            CardAction::new("ca-del", Icon::Trash, "删除")
                .danger()
                .into_any_element(),
        ])
        .into_any_element()
}

pub fn floating(
    g: &mut Gallery,
    window: &mut Window,
    cx: &mut Context<Gallery>,
) -> impl IntoElement {
    let t = Theme::of(window, cx);
    let p = t.palette;
    let e = cx.entity();
    let hold = g.hold_open;
    let cell = |id: &'static str, name: &'static str, kind: sand::Kind, color: Rgb| {
        row()
            .id(id)
            .h(px(t.scale.row_height))
            .px(px(10.0))
            .gap(px(8.0))
            .child(KindMark::new(ElementId::Name(format!("{id}-mark").into()), kind).color(color))
            .child(name)
    };
    let hover_target = HoverCard::new(
        "hover-lin",
        cell("cell-lin", "林岚", sand::Kind::Element, p.story(Story::S1)),
        |window, cx| card(&Theme::of(window, cx)),
    )
    .force_open(hold);
    let more_bounds = overlay::use_bounds("more-bounds", window, cx);
    let em = e.clone();
    let more = div()
        .relative()
        .child(overlay::probe(more_bounds.clone()))
        .child(
            IconButton::new("i-more", Icon::More)
                .selected(g.menu_open)
                .on_click(move |_, _, cx| {
                    em.update(cx, |g, cx| {
                        g.menu_open = !g.menu_open;
                        cx.notify();
                    })
                }),
        );
    let floated = (g.menu_open)
        .then(|| *more_bounds.read(cx))
        .flatten()
        .map(|b| {
            let ed = e.clone();
            overlay::float(
                overlay::Place::below(b, 6.0),
                overlay::Layer::Popover,
                div()
                    .on_mouse_down_out(move |_, _, cx| {
                        ed.update(cx, |g, cx| {
                            g.menu_open = false;
                            cx.notify();
                        })
                    })
                    .child(menu_240(&t)),
            )
        });
    let ed = e.clone();
    let open_dialog = Button::new("open-dialog", "删除这本书…")
        .danger()
        .icon(Icon::Trash)
        .on_click(move |_, _, cx| {
            ed.update(cx, |g, cx| {
                g.dialog_open = true;
                cx.notify();
            })
        });
    let en = e.clone();
    let notice_toggle = Button::new("toggle-notice", "通知").on_click(move |_, _, cx| {
        en.update(cx, |g, cx| {
            g.notice = !g.notice;
            cx.notify();
        })
    });
    let dialog = g.dialog_open.then(|| {
        let close = e.clone();
        let cancel = e.clone();
        let confirm = e.clone();
        Dialog::new("dialog", "永久删除《雾港》？")
            .eyebrow("最近删除")
            .subtitle("书里的 24 章、61 个要素和全部快照会一起删除。")
            .body(
                row()
                    .gap(px(10.0))
                    .child(Switch::new("dlg-switch", true))
                    .child("同时删除导出的 Markdown 文件夹"),
            )
            .status(Progress::new(Some(0.4)))
            .action(Button::new("dlg-cancel", "取消").on_click(move |_, _, cx| {
                cancel.update(cx, |g, cx| {
                    g.dialog_open = false;
                    cx.notify();
                })
            }))
            .action(
                Button::new("dlg-ok", "永久删除")
                    .danger()
                    .icon(Icon::Trash)
                    .on_click(move |_, _, cx| {
                        confirm.update(cx, |g, cx| {
                            g.dialog_open = false;
                            cx.notify();
                        })
                    }),
            )
            .on_close(move |_, cx| {
                close.update(cx, |g, cx| {
                    g.dialog_open = false;
                    cx.notify();
                })
            })
    });
    div()
        .size_full()
        .p(px(32.0))
        .flex()
        .flex_row()
        .gap(px(40.0))
        .child(col().gap(px(24.0)).child(menu_240(&t)).child(menu_320(&t)))
        .child(
            col()
                .gap(px(18.0))
                .w(px(300.0))
                .child(
                    row()
                        .gap(px(10.0))
                        .child(more)
                        .child(open_dialog)
                        .child(notice_toggle),
                )
                .child(hover_target)
                .child(div().h(px(260.0)).when(!hold, |el| el.child(card(&t)))),
        )
        .child(
            col()
                .gap(px(28.0))
                .w(px(320.0))
                .child(
                    EmptyState::new("empty-el", "还没有要素")
                        .mark(sand::Kind::Element)
                        .action(Button::new("empty-new", "新建要素")),
                )
                .child(
                    EmptyState::new("empty-view", "这里还空着")
                        .icon(Icon::Furin)
                        .hint("新建章节", "⌘N")
                        .hint("全局搜索", "⌘K")
                        .hint("时间线", "⌘⇧T"),
                )
                .when(g.loaders, |el| {
                    el.child(
                        row()
                            .gap(px(28.0))
                            .child(Loading::new("load-block").label("载入中").immediate())
                            .child(
                                Loading::new("load-inline")
                                    .inline()
                                    .label("同步")
                                    .immediate(),
                            ),
                    )
                })
                .child(
                    col()
                        .gap(px(14.0))
                        .child(Progress::new(Some(0.62)))
                        .when(g.loaders, |el| el.child(Progress::new(None))),
                )
                .child(
                    col()
                        .gap(px(10.0))
                        .child(
                            NotificationPill::new("notice", "已导出到「雾港.driftingbook」")
                                .icon(Icon::StatusDone)
                                .shown(g.notice),
                        )
                        .child(
                            NotificationPill::new("notice-2", "同步失败，稍后重试")
                                .icon(Icon::StatusWarning)
                                .danger()
                                .action(Button::new("notice-retry", "重试")),
                        ),
                ),
        )
        .children(floated)
        .children(dialog)
}

// ── 纸与栏 ──────────────────────────────────────────────────────────────

pub fn surfaces(
    g: &mut Gallery,
    window: &mut Window,
    cx: &mut Context<Gallery>,
) -> impl IntoElement {
    let t = Theme::of(window, cx);
    let p = t.palette;
    let s = t.scale;
    let rail = t.density.rail();
    let e = cx.entity();

    // 1. BarHeader + InlineEdit::display_trigger + Button::text() + SectionHeader
    let inline_focus = g.inline_edit.read(cx).field().map(|f| f.focus_handle(cx));
    let bar_title: AnyElement = if let Some(field) = g.inline_edit.read(cx).field().cloned() {
        div().w(px(200.0)).child(field).into_any_element()
    } else {
        let ie = g.inline_edit.clone();
        let current = g.inline_title.to_string();
        row()
            .gap(px(space::S2))
            .min_w_0()
            .child(
                InlineEdit::display_trigger(
                    "demo-inline-trigger",
                    g.inline_title.clone(),
                    &t,
                    Role::Structure,
                    true,
                )
                .on_click(move |_, window, cx| {
                    let initial = current.clone();
                    ie.update(cx, |ed, cx| {
                        ed.start(initial, Some("章节标题".into()), window, cx);
                    });
                }),
            )
            .child(tag("InlineEdit", &t))
            .into_any_element()
    };

    let chrome_box = flat_surface(
        p.paper,
        div()
            .w_full()
            .rounded(px(radius::SM))
            .border(px(surface::HAIRLINE))
            .border_color(p.hairline())
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(
                BarHeader::new("demo-bar-header")
                    .border_bottom(true)
                    .leading(sand::icon(Icon::OpenBook, 15.0, p.ink(2).solid()))
                    .title(bar_title)
                    .trailing(
                        row()
                            .gap(px(space::S1))
                            .child(
                                Button::new("bar-filter", "筛选")
                                    .text()
                                    .small()
                                    .icon(Icon::Sort),
                            )
                            .child(
                                PanelIconButton::new("bar-add", Icon::Plus)
                                    .accent()
                                    .label("新建"),
                            )
                            .child(PanelIconButton::new("bar-more", Icon::More).label("更多")),
                    ),
            )
            .child(
                col()
                    .px(px(rail.pad_x))
                    .py(px(rail.pad_y))
                    .gap(px(rail.card_gap))
                    .child(
                        row()
                            .gap(px(space::S3))
                            .flex_wrap()
                            .child(
                                Button::new("surf-primary", "保存")
                                    .primary()
                                    .small()
                                    .icon(Icon::Check),
                            )
                            .child(Button::new("surf-secondary", "导出").small())
                            .child(
                                Button::new("surf-danger", "移除")
                                    .danger()
                                    .small()
                                    .icon(Icon::Trash),
                            )
                            .child(Button::new("surf-text", "文字按钮").text().icon(Icon::Edit))
                            .child(
                                Button::new("surf-text-compact", "紧凑文字")
                                    .text()
                                    .small()
                                    .icon(Icon::Plus),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(surface::HAIRLINE))
                            .bg(p.subtle_hairline()),
                    )
                    .child(
                        SectionHeader::new("大纲分组 · CAPTION")
                            .count("12")
                            .leading(sand::icon(Icon::ChevronDown, 12.0, p.ink(3).solid()))
                            .trailing(Button::new("sh-cap-act", "全部折叠").text().small()),
                    )
                    .child(
                        SectionHeader::new("章节与人物 · Structure")
                            .structure()
                            .count("24 / 61")
                            .leading(
                                KindMark::new("sh-str-mark", sand::Kind::Chapter(1))
                                    .color(p.story(Story::S2)),
                            )
                            .trailing(
                                PanelIconButton::new("sh-str-add", Icon::Plus)
                                    .accent()
                                    .label("新增"),
                            ),
                    ),
            ),
    );

    // 2. paper::slip_card + paper::flat_surface + scroll_y isolated container
    let scroll_rows = [
        ("第一章　灯塔", sand::Kind::Chapter(0), Story::S1, "2,840"),
        ("第二章　北岸", sand::Kind::Chapter(1), Story::S2, "3,120"),
        ("第三章　雾港", sand::Kind::Chapter(2), Story::S3, "1,960"),
        ("第四章　信", sand::Kind::Chapter(3), Story::S4, "2,410"),
        ("林岚", sand::Kind::Element, Story::S1, "18 次"),
        ("守塔人", sand::Kind::Element, Story::S5, "14 次"),
        ("旧码头", sand::Kind::Element, Story::S3, "9 次"),
        (
            "雾里的回声",
            sand::Kind::Drift { loose: false },
            Story::S6,
            "构想",
        ),
    ];
    let row_h = t.density.column().row(&s);
    let isolated_list = flat_surface(
        p.desk,
        scroll_y("demo-scroll-y")
            .w_full()
            .h(px(114.0))
            .rounded(px(radius::SM))
            .border(px(surface::HAIRLINE))
            .border_color(p.subtle_hairline())
            .py(px(space::S1))
            .flex()
            .flex_col()
            .children(
                scroll_rows
                    .iter()
                    .enumerate()
                    .map(|(i, (name, kind, story, stat))| {
                        row()
                            .h(px(row_h))
                            .flex_none()
                            .px(px(space::S4))
                            .justify_between()
                            .gap(px(space::S3))
                            .child(
                                row()
                                    .gap(px(space::S3))
                                    .min_w_0()
                                    .child(
                                        KindMark::new(
                                            ElementId::Name(format!("scroll-row-mark-{i}").into()),
                                            *kind,
                                        )
                                        .color(p.story(*story)),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .type_px(s.secondary, s.line_body)
                                            .text_color(p.ink(2).solid())
                                            .child(*name),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .font_role(Role::Index)
                                    .tabular_nums()
                                    .type_px(s.caption, s.line_caption)
                                    .text_color(p.ink(3).solid())
                                    .child(*stat),
                            )
                    }),
            ),
    );
    let slip_demo = slip_card(
        "demo-slip-card",
        Some("gallery-slip-card"),
        &t,
        Some("纸片卡片 · slip_card + scroll_y".into()),
        Some(
            Button::new("slip-more", "全部 8 条")
                .text()
                .small()
                .into_any_element(),
        ),
        vec![
            div()
                .type_px(s.caption, s.line_caption)
                .text_color(p.ink(3).solid())
                .child("内嵌 flat_surface(desk) + scroll_y 隔离滚轮事件，不向外层页面穿透。")
                .into_any_element(),
            isolated_list.into_any_element(),
        ],
    );

    // 3. traces showcase (Seal, Choices, Ticks, Leaf, Traced, Mount, AddMark)
    let e_seal = e.clone();
    let e_seal2 = e.clone();
    let e_choice = e.clone();
    let e_ticks = e.clone();
    let e_leaf = e.clone();
    let e_add = e.clone();
    let add_label = if g.trace_added == 0 {
        "AddMark".to_owned()
    } else {
        format!("AddMark +{}", g.trace_added)
    };
    let traces_demo = slip_card(
        "demo-traces-card",
        Some("gallery-traces-card"),
        &t,
        Some("砂笔控件 · traces".into()),
        Some(tag("无框 · 悬停浮环", &t).into_any_element()),
        vec![
            row()
                .w_full()
                .items_start()
                .justify_between()
                .gap(px(space::S7))
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(rail.card_gap))
                        .child(
                            row()
                                .gap(px(space::S7))
                                .child(
                                    Seal::new("tr-seal-on", g.trace_seal, "已完稿")
                                        .text("已完稿")
                                        .on_change(move |on, _, cx| {
                                            e_seal.update(cx, |g, cx| {
                                                g.trace_seal = on;
                                                cx.notify();
                                            });
                                        }),
                                )
                                .child(
                                    Seal::new("tr-seal-off", !g.trace_seal, "待校对")
                                        .text("待校对")
                                        .on_change(move |on, _, cx| {
                                            e_seal2.update(cx, |g, cx| {
                                                g.trace_seal = !on;
                                                cx.notify();
                                            });
                                        }),
                                )
                                .child(
                                    row()
                                        .gap(px(space::S2))
                                        .child(AddMark::new("tr-add", "新增一条").on_press(
                                            move |_, cx| {
                                                e_add.update(cx, |g, cx| {
                                                    g.trace_added += 1;
                                                    cx.notify();
                                                });
                                            },
                                        ))
                                        .child(tag(add_label, &t)),
                                ),
                        )
                        .child(
                            Choices::new(
                                "tr-choices",
                                vec!["初稿".into(), "修订".into(), "定稿".into()],
                                g.trace_choice,
                            )
                            .name("稿件状态")
                            .on_pick(move |pick, _, cx| {
                                e_choice.update(cx, |g, cx| {
                                    g.trace_choice = pick;
                                    cx.notify();
                                });
                            }),
                        )
                        .child(
                            Ticks::new(
                                "tr-ticks",
                                vec![
                                    ("人物".into(), g.trace_ticks[0]),
                                    ("地点".into(), g.trace_ticks[1]),
                                    ("物件".into(), g.trace_ticks[2]),
                                    ("线索".into(), g.trace_ticks[3]),
                                ],
                            )
                            .on_toggle(move |ix, on, _, cx| {
                                e_ticks.update(cx, |g, cx| {
                                    if let Some(slot) = g.trace_ticks.get_mut(ix) {
                                        *slot = on;
                                    }
                                    cx.notify();
                                });
                            }),
                        )
                        .child(
                            row()
                                .gap(px(space::S7))
                                .child(
                                    Traced::new("tr-entry-1", "第三章　雾港")
                                        .mark(sand::Kind::Chapter(2), Some(p.story(Story::S2)))
                                        .on_press(|_, _| {}),
                                )
                                .child(
                                    Traced::new("tr-entry-2", "林岚")
                                        .mark(sand::Kind::Element, Some(p.story(Story::S1)))
                                        .bare(true),
                                ),
                        ),
                )
                .child(
                    row()
                        .flex_none()
                        .items_start()
                        .gap(px(space::S5))
                        .child(
                            Leaf::new(
                                "tr-leaf",
                                g.trace_leaf_filled.then(|| LeafDay {
                                    year: 2026,
                                    month: 12,
                                    day: 12,
                                    weekday: "周六".into(),
                                }),
                            )
                            .name("写作日期")
                            .on_press(move |_, cx| {
                                e_leaf.update(cx, |g, cx| {
                                    g.trace_leaf_filled = !g.trace_leaf_filled;
                                    cx.notify();
                                });
                            }),
                        )
                        .child(Mount::new("tr-mount").name("插图画框")),
                )
                .into_any_element(),
        ],
    );

    // 4. sheet preview (side_sheet_header & side_sheet_frame, Docked / Floating)
    let docked = g.preview_sheet_placement == SheetPlacement::Docked;
    let e_seg = e.clone();
    let e_toggle = e.clone();
    let sheet_controls = SectionHeader::new("侧滑稿纸 · sheet")
        .structure()
        .count(if docked { "Docked" } else { "Floating" })
        .trailing(
            Segmented::new(
                "demo-sheet-placement",
                ["浮层", "停靠"],
                usize::from(docked),
            )
            .on_change(move |i, _, cx| {
                e_seg.update(cx, |g, cx| {
                    g.preview_sheet_placement = if i == 0 {
                        SheetPlacement::Floating
                    } else {
                        SheetPlacement::Docked
                    };
                    cx.notify();
                });
            }),
        );
    let sheet_header = side_sheet_header(
        row()
            .gap(px(space::S2))
            .min_w_0()
            .child(
                KindMark::new("sheet-preview-mark", sand::Kind::Chapter(2))
                    .color(p.story(Story::S2)),
            )
            .child(
                div()
                    .truncate()
                    .font_role(Role::Structure)
                    .weight(weight::BOLD)
                    .type_px(s.secondary, s.line_body)
                    .text_color(p.ink(1).solid())
                    .child("第三章　雾港"),
            )
            .into_any_element(),
        vec![
            PanelIconButton::new(
                "sheet-preview-toggle",
                if docked {
                    Icon::WindowRestore
                } else {
                    Icon::Split
                },
            )
            .label(if docked {
                "切换为浮层"
            } else {
                "停靠到右侧"
            })
            .on_click(move |_, _, cx| {
                e_toggle.update(cx, |g, cx| {
                    g.preview_sheet_placement = match g.preview_sheet_placement {
                        SheetPlacement::Floating => SheetPlacement::Docked,
                        SheetPlacement::Docked => SheetPlacement::Floating,
                    };
                    cx.notify();
                });
            })
            .into_any_element(),
            PanelIconButton::new("sheet-preview-close", Icon::Close)
                .label("关闭")
                .into_any_element(),
        ],
        window,
        cx,
    );
    let sheet_body = scroll_y("sheet-preview-body")
        .size_full()
        .px(px(space::S7))
        .py(px(space::S6))
        .flex()
        .flex_col()
        .gap(px(space::S4))
        .child(
            div()
                .font_role(Role::Index)
                .tabular_nums()
                .type_px(s.micro, s.line_micro)
                .text_color(p.ink(3).solid())
                .child(if docked {
                    "Docked · 与画布并排分栏"
                } else {
                    "Floating · 悬于画布右侧"
                }),
        )
        .child(
            div()
                .font_role(Role::Prose)
                .type_px(s.body, s.line_body + 6.0)
                .text_color(p.ink(1).solid())
                .child(PROSE[0]),
        )
        .child(
            div()
                .font_role(Role::Index)
                .tabular_nums()
                .type_px(s.caption, s.line_caption)
                .text_color(p.ink(3).solid())
                .child("1,420 字 · 修订中"),
        )
        .into_any_element();
    let sheet_frame = side_sheet_frame(
        "gallery-side-sheet",
        docked,
        0.54,
        320.0,
        "调整侧滑稿纸宽度".into(),
        sheet_header,
        sheet_body,
        window,
        cx,
    );
    let canvas_nodes = [
        ("灯塔", sand::Kind::Element, Story::S1),
        ("北岸", sand::Kind::Storyline, Story::S2),
        ("旧码头", sand::Kind::Element, Story::S3),
    ];
    let main_canvas = div()
        .size_full()
        .p(px(space::S6))
        .bg(p.desk.solid())
        .flex()
        .flex_col()
        .gap(px(space::S4))
        .child(tag("filled canvas", &t))
        .children(
            canvas_nodes
                .iter()
                .enumerate()
                .map(|(i, (name, kind, story))| {
                    div()
                        .w(px(164.0))
                        .px(px(space::S4))
                        .py(px(space::S3))
                        .rounded(px(radius::SM))
                        .bg(p.paper.solid())
                        .border(px(surface::HAIRLINE))
                        .border_color(p.hairline())
                        .flex()
                        .items_center()
                        .gap(px(space::S3))
                        .child(
                            KindMark::new(
                                ElementId::Name(format!("sheet-canvas-node-{i}").into()),
                                *kind,
                            )
                            .color(p.story(*story)),
                        )
                        .child(
                            div()
                                .type_px(s.secondary, s.line_body)
                                .text_color(p.ink(2).solid())
                                .child(*name),
                        )
                }),
        )
        .into_any_element();
    let noop_resize: dr_ui::components::OnSheetResize = Rc::new(|_, _, _| {});
    let sheet_stage = div()
        .w_full()
        .h(px(300.0))
        .rounded(px(radius::SM))
        .border(px(surface::HAIRLINE))
        .border_color(p.hairline())
        .overflow_hidden()
        .child(if docked {
            with_side_sheet(
                main_canvas,
                Some((0.54, docked_sheet_wrap(sheet_frame), noop_resize)),
                None,
            )
        } else {
            with_side_sheet(
                main_canvas,
                None,
                Some(floating_sheet_area(|_, _, _| {}, sheet_frame)),
            )
        });
    let sheet_demo = col()
        .w_full()
        .gap(px(space::S3))
        .child(sheet_controls)
        .child(sheet_stage);

    // 5. dr_ui::charts preview (5-level sand-ink heatmap legend + sample strip + dashed ref canvas)
    let heat_legend = row()
        .gap(px(space::S1))
        .child(tag("少", &t))
        .children((0u8..=4).map(|level| {
            div()
                .size(px(11.0))
                .rounded(px(radius::XS))
                .bg(charts::heat_level_color(p, level))
                .when(level == 0, |el| {
                    el.border(px(surface::HAIRLINE))
                        .border_color(p.subtle_hairline())
                })
        }))
        .child(tag("多", &t));

    // Deterministic synthetic 42-week daily word counts fed through quartile_level.
    let weeks = 42usize;
    let total_days = weeks * 7;
    let daily: Vec<u64> = (0..total_days)
        .map(|i| {
            let phase = (i * 37 + (i / 7) * 19 + 11) % 29;
            if phase < 7 {
                0
            } else {
                ((phase - 6) as u64) * 140
            }
        })
        .collect();
    let mut sorted_nonzero: Vec<u64> = daily.iter().copied().filter(|&v| v > 0).collect();
    sorted_nonzero.sort_unstable();
    let start_day = charts::heatmap_start("2026-12-12");
    let start_num = charts::day_number(&start_day) + ((charts::HEATMAP_WEEKS - weeks) as i64) * 7;
    let first_label = charts::short_date(&charts::day_of_number(start_num)).to_owned();
    let mid_label =
        charts::short_date(&charts::day_of_number(start_num + (total_days / 2) as i64)).to_owned();
    let end_label = charts::short_date("2026-12-12").to_owned();

    let heatmap_strip = col()
        .w_full()
        .gap(px(space::S2))
        .child(row().gap(px(3.0)).children((0..weeks).map(|w| {
            col().gap(px(3.0)).children((0..7).map(|d| {
                let v = daily[w * 7 + d];
                let lvl = charts::quartile_level(v, &sorted_nonzero);
                div()
                    .size(px(10.0))
                    .rounded(px(radius::XS))
                    .bg(charts::heat_level_color(p, lvl))
            }))
        })))
        .child(
            row()
                .w(px((weeks as f32) * 13.0 - 3.0))
                .justify_between()
                .child(tag(first_label, &t))
                .child(tag(mid_label, &t))
                .child(tag(end_label, &t)),
        );

    let bar_values: [u64; 14] = [
        420, 1280, 1850, 960, 0, 1540, 2380, 1120, 1680, 740, 2140, 1490, 2620, 1760,
    ];
    let target_words: f32 = 1500.0;
    let max_words: f32 = 2800.0;
    let bar_levels: Vec<u8> = bar_values
        .iter()
        .map(|&v| charts::quartile_level(v, &sorted_nonzero))
        .collect();
    let palette = p;
    let ref_canvas = col()
        .w_full()
        .gap(px(space::S1))
        .child(
            div().w_full().h(px(92.0)).child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let ox = f32::from(bounds.origin.x);
                        let oy = f32::from(bounds.origin.y);
                        let w = f32::from(bounds.size.width);
                        let h = f32::from(bounds.size.height);
                        let plot_top = oy + 6.0;
                        let plot_h = (h - 14.0).max(1.0);
                        let base_y = plot_top + plot_h;
                        // Baseline hairline
                        window.paint_quad(gpui::fill(
                            gpui::Bounds::new(
                                gpui::point(px(ox), px(base_y)),
                                gpui::size(px(w), px(surface::HAIRLINE)),
                            ),
                            palette.hairline(),
                        ));
                        // Weekly vertical dashed guides
                        let step = w / bar_values.len() as f32;
                        for &col_idx in &[0usize, 7] {
                            let gx = ox + col_idx as f32 * step;
                            charts::paint_dashed_vline(
                                window,
                                gx,
                                plot_top,
                                base_y,
                                palette.ink(4).alpha(0.45),
                            );
                        }
                        // Daily bars in sand-ink scale
                        let bar_w = (step - 8.0).max(6.0);
                        for (i, (&val, &lvl)) in
                            bar_values.iter().zip(bar_levels.iter()).enumerate()
                        {
                            let bh = (val as f32 / max_words) * plot_h;
                            let bx = ox + i as f32 * step + 4.0;
                            let by = base_y - bh.max(2.0);
                            window.paint_quad(
                                gpui::fill(
                                    gpui::Bounds::new(
                                        gpui::point(px(bx), px(by)),
                                        gpui::size(px(bar_w), px(bh.max(2.0))),
                                    ),
                                    charts::heat_level_color(palette, lvl),
                                )
                                .corner_radii(px(radius::XS)),
                            );
                        }
                        // Horizontal dashed target reference line
                        let target_y = base_y - (target_words / max_words) * plot_h;
                        charts::paint_dashed_hline(
                            window,
                            ox,
                            ox + w,
                            target_y,
                            palette.accent.alpha(0.75),
                        );
                    },
                )
                .size_full(),
            ),
        )
        .child(
            row()
                .w_full()
                .justify_between()
                .child(tag("近 14 日字数 · paint_dashed_hline / vline", &t))
                .child(
                    div()
                        .font_role(Role::Index)
                        .tabular_nums()
                        .type_px(s.micro, s.line_micro)
                        .text_color(p.accent.solid())
                        .child("目标 1,500 字/日"),
                ),
        );

    let charts_demo = slip_card(
        "demo-charts-card",
        Some("gallery-charts-card"),
        &t,
        Some("图表原语 · dr_ui::charts".into()),
        Some(heat_legend.into_any_element()),
        vec![
            heatmap_strip.into_any_element(),
            ref_canvas.into_any_element(),
        ],
    );

    let page = scroll_y("surfaces")
        .size_full()
        .px(px(space::S10))
        .py(px(space::S8))
        .flex()
        .flex_row()
        .items_start()
        .gap(px(space::S9))
        .child(
            col()
                .w(px(588.0))
                .flex_none()
                .gap(px(rail.section_gap))
                .child(chrome_box)
                .child(slip_demo)
                .child(traces_demo),
        )
        .child(
            col()
                .flex_1()
                .min_w_0()
                .gap(px(rail.section_gap))
                .child(sheet_demo)
                .child(charts_demo),
        );
    InlineEdit::wrap_outside_blur(page, inline_focus)
}

// ── 砂笔 ────────────────────────────────────────────────────────────────

pub fn sand(g: &mut Gallery, window: &mut Window, cx: &mut Context<Gallery>) -> impl IntoElement {
    let t = Theme::of(window, cx);
    let p = t.palette;
    let e = cx.entity();
    let icons = div()
        .w(px(560.0))
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(10.0))
        .children(
            Icon::ALL
                .iter()
                .filter(|i| **i != Icon::Thinking)
                .map(|icon| {
                    div()
                        .size(px(24.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(sand::icon(*icon, 16.0, p.ink(2).solid()))
                }),
        );
    let kinds = [
        sand::Kind::Chapter(0),
        sand::Kind::Chapter(1),
        sand::Kind::Chapter(2),
        sand::Kind::Chapter(3),
        sand::Kind::Chapter(4),
        sand::Kind::Chapter(5),
        sand::Kind::Element,
        sand::Kind::Storyline,
        sand::Kind::Category,
        sand::Kind::Drift { loose: false },
        sand::Kind::Drift { loose: true },
        sand::Kind::DriftGroup,
        sand::Kind::Material,
        sand::Kind::All,
    ];
    let marks = |hollow: bool, scale: f32| {
        row()
            .gap(px(12.0))
            .children(kinds.iter().enumerate().map(move |(i, k)| {
                let color = p.story(Story::ALL[i % 6]);
                KindMark::new(
                    ElementId::Name(format!("k-{hollow}-{scale}-{i}").into()),
                    *k,
                )
                .color(color)
                .hollow(hollow)
                .scale(scale)
            }))
    };
    let names = [
        ("第一章　灯塔", sand::Kind::Chapter(0), Story::S1),
        ("第二章　北岸", sand::Kind::Chapter(1), Story::S2),
        ("林岚", sand::Kind::Element, Story::S3),
        ("守塔人", sand::Kind::Element, Story::S4),
    ];
    let cells = col()
        .w(px(260.0))
        .gap(px(6.0))
        .children(names.iter().enumerate().map(|(i, (name, kind, story))| {
            let e = e.clone();
            let place = matches!(kind, sand::Kind::Chapter(_));
            SandCell::new(ElementId::Name(format!("cell-{i}").into()), *name)
                .mark(*kind)
                .color(p.story(*story))
                .font(if place { Role::Structure } else { Role::Ui })
                .selected(g.cell == i)
                .on_click(move |_, _, cx| {
                    e.update(cx, |g, cx| {
                        g.cell = i;
                        cx.notify();
                    })
                })
        }))
        // A lane that opens nothing: no ring.
        .child(
            SandCell::new("cell-loose", "未归属")
                .mark(sand::Kind::Storyline)
                .hollow(true)
                .disabled(true),
        );
    let labels = ["本周", "本月", "全书", "待写"];
    let er = e.clone();
    let readouts = col()
        .w(px(300.0))
        .gap(px(10.0))
        .children(labels.iter().enumerate().map(|(i, label)| {
            row()
                .gap(px(12.0))
                .child(
                    div()
                        .w(px(40.0))
                        .font_role(Role::Index)
                        .text_color(p.ink(3).solid())
                        .child(*label),
                )
                .child(
                    div().flex_1().child(
                        Readout::new(ElementId::Name(format!("ro-{i}").into()), g.readouts[i])
                            .color(p.story(Story::ALL[i])),
                    ),
                )
        }))
        .child(
            Button::new("ro-shuffle", "换一组")
                .small()
                .on_click(move |_, _, cx| {
                    er.update(cx, |g, cx| {
                        g.readouts.rotate_left(1);
                        cx.notify();
                    })
                }),
        );
    let thinking = row()
        .gap(px(14.0))
        .child(sand::thinking(16.0, p.ink(2).solid(), g.thinking, window))
        .child(sand::thinking(16.0, p.ink(2).solid(), false, window));
    div()
        .size_full()
        .p(px(32.0))
        .flex()
        .flex_row()
        .gap(px(48.0))
        .child(
            col()
                .gap(px(24.0))
                .child(icons)
                .child(marks(false, 1.0))
                .child(marks(true, 1.0))
                .child(marks(false, 2.0)),
        )
        .child(
            col()
                .gap(px(28.0))
                .child(cells)
                .child(readouts)
                .child(thinking),
        )
}

// ── 过渡 ────────────────────────────────────────────────────────────────

pub fn motion(g: &mut Gallery, window: &mut Window, cx: &mut Context<Gallery>) -> impl IntoElement {
    let t = Theme::of(window, cx);
    let p = t.palette;
    let e = cx.entity();
    let sheets: [(&str, &str); 3] = [
        ("第三章　雾港", PROSE[0]),
        ("第四章　信", PROSE[1]),
        ("第五章　回", PROSE[2]),
    ];
    let es = e.clone();
    let turn = col()
        .gap(px(12.0))
        .child(row().gap(px(10.0)).children((0..3).map(|i| {
            let es = es.clone();
            Pill::new(sheets[i].0);
            IconButton::new(
                ElementId::Name(format!("sheet-{i}").into()),
                [Icon::FileText, Icon::Comment, Icon::OpenBook][i],
            )
            .selected(g.sheet == i)
            .on_click(move |_, _, cx| {
                es.update(cx, |g, cx| {
                    g.sheet = i;
                    cx.notify();
                })
            })
        })))
        .child(div().w(px(520.0)).h(px(300.0)).child(PageTurn::new(
            "turn",
            sheets[g.sheet].0,
            move |key, window, cx| {
                let t = Theme::of(window, cx);
                let p = t.palette;
                let (title, body) = sheets
                    .iter()
                    .find(|(title, _)| *title == key.as_ref())
                    .copied()
                    .unwrap_or(sheets[0]);
                paper(&t)
                    .size_full()
                    .p(px(36.0))
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .font_role(Role::Prose)
                    .text_color(p.ink(1).solid())
                    .child(div().type_px(22.0, 36.0).weight(weight::BOLD).child(title))
                    .child(div().type_px(17.0, 30.0).child(body))
                    .into_any_element()
            },
        )));
    let panels = ["章节", "要素", "构想"];
    let ep = e.clone();
    let panel_open = g.panel_open;
    let push = col()
        .gap(px(12.0))
        .child(
            // A sidebar half's Panel Tabs: the block rides the panel's push
            // and a click on the open tab closes the half.
            Segmented::new("push-tabs", panels, g.panel)
                .font(Role::Structure)
                .text_size(t.scale.label)
                .motion(motion::PUSH)
                .report_selected()
                .on_change(move |i, _, cx| {
                    ep.update(cx, |g, cx| {
                        if i == g.panel {
                            g.panel_open = !g.panel_open;
                        } else {
                            g.panel = i;
                            g.panel_open = true;
                        }
                        cx.notify();
                    })
                }),
        )
        .child(
            div()
                .w(px(260.0))
                .h(px(300.0))
                .border_l(px(0.5))
                .border_r(px(0.5))
                .border_color(p.hairline())
                .when(panel_open, |el| {
                    let rows: Vec<(&str, sand::Kind)> = match panels[g.panel] {
                        "章节" => vec![
                            ("第一章　灯塔", sand::Kind::Chapter(0)),
                            ("第二章　北岸", sand::Kind::Chapter(1)),
                            ("第三章　雾港", sand::Kind::Chapter(2)),
                        ],
                        "要素" => vec![
                            ("林岚", sand::Kind::Element),
                            ("守塔人", sand::Kind::Element),
                            ("旧港", sand::Kind::Element),
                        ],
                        _ => vec![
                            ("雾里的回声", sand::Kind::Drift { loose: false }),
                            ("第三封信", sand::Kind::Drift { loose: true }),
                        ],
                    };
                    let key = panels[g.panel];
                    el.child(
                        div()
                            .size_full()
                            .bg(p.desk.solid())
                            .py(px(8.0))
                            .flex()
                            .flex_col()
                            .children(rows.into_iter().enumerate().map(|(i, (name, kind))| {
                                row()
                                    .h(px(t.scale.row_height))
                                    .px(px(12.0))
                                    .gap(px(8.0))
                                    .child(
                                        KindMark::new(
                                            ElementId::Name(format!("push-{key}-{i}").into()),
                                            kind,
                                        )
                                        .color(p.story(Story::ALL[i])),
                                    )
                                    .child(name)
                            })),
                    )
                }),
        );
    let ew = e.clone();
    // The selected pill is a chapter; dragging reorders the row and the
    // selection stays with its chapter.
    let order = g.wave_order.clone();
    let chosen = g.pill.min(5);
    let selected = order.iter().position(|c| *c == chosen).unwrap_or(0);
    let pick = order.clone();
    let ed = e.clone();
    let wave = PillGroup::new(
        "wave",
        order
            .iter()
            .map(|&c| {
                Pill::new(format!("第{}章", ["一", "二", "三", "四", "五", "六"][c]))
                    .mark(sand::Kind::Chapter(c as u8), Some(p.story(Story::ALL[c])))
                    .preview(c == 5)
            })
            .collect(),
        selected,
    )
    .on_change(move |i, _, cx| {
        let c = pick[i];
        ew.update(cx, |g, cx| {
            g.pill = c;
            cx.notify();
        })
    })
    .draggable(WaveDrag, move |drag: &WaveDrag, to, _, cx| {
        ed.update(cx, |g, cx| {
            let c = g.wave_order.remove(drag.0);
            g.wave_order.insert(to, c);
            cx.notify();
        })
    });
    div()
        .size_full()
        .p(px(32.0))
        .flex()
        .flex_col()
        .gap(px(28.0))
        .child(wave)
        .child(row().gap(px(48.0)).items_start().child(turn).child(push))
        .child(
            row()
                .w(px(720.0))
                .justify_center()
                .child(dock(g, window, cx)),
        )
}

/// A wave pill in the hand: where it was picked up.
struct WaveDrag(usize);

/// A dock pill in the hand.
struct DockDrag(usize);

/// The tab dock: chapters, an element, a split of two elements and a
/// drift (a preview), marks at rest and pills under the hand.
fn dock(g: &Gallery, window: &mut Window, cx: &mut Context<Gallery>) -> impl IntoElement {
    let t = Theme::of(window, cx);
    let p = t.palette;
    let story = |i: usize| Some(p.story(Story::ALL[i]));
    let tab = |i: usize| -> DockTab {
        match i {
            0 => DockTab::new(Pill::new("第三章　雾港").mark(sand::Kind::Chapter(2), story(2))),
            1 => DockTab::new(Pill::new("第四章　信").mark(sand::Kind::Chapter(3), story(3))),
            2 => DockTab::new(Pill::new("林岚").mark(sand::Kind::Element, story(0))),
            3 => {
                let halves = [("守塔人", story(1)), ("旧港", story(4))];
                DockTab::new(
                    Pill::new("守塔人　旧港")
                        .key("split")
                        .mark(sand::Kind::Element, story(1))
                        .content(move |window, cx| {
                            let p = Theme::of(window, cx).palette;
                            let mut both = row().gap(px(8.0));
                            for (n, (name, color)) in halves.into_iter().enumerate() {
                                if n > 0 {
                                    both = both.child(
                                        div().w(px(1.0)).h(px(12.0)).bg(p.rule_strong.solid()),
                                    );
                                }
                                let mark = KindMark::new(
                                    ElementId::Name(format!("dock-split-{n}").into()),
                                    sand::Kind::Element,
                                );
                                let mark = match color {
                                    Some(c) => mark.color(c),
                                    None => mark,
                                };
                                both = both.child(row().gap(px(6.0)).child(mark).child(name));
                            }
                            both.into_any_element()
                        }),
                )
                .marks(
                    halves.map(|(_, color)| DockMark::new(sand::Kind::Element, color)),
                    0,
                )
            }
            _ => DockTab::new(
                Pill::new("雾里的回声")
                    .mark(sand::Kind::Drift { loose: false }, None)
                    .preview(true),
            ),
        }
    };
    let order = g.dock_order.clone();
    let active = order.iter().position(|&i| i == g.dock_active);
    let (pick, ed, el) = (order.clone(), cx.entity(), cx.entity());
    let ec = cx.entity();
    let locked = g.dock_locked;
    TabDock::new("dock", order.iter().map(|&i| tab(i)).collect(), active)
        .locked(locked)
        .leading(move |_, _| {
            let el = el.clone();
            IconButton::new(
                "dock-lock",
                if locked {
                    Icon::LockShut
                } else {
                    Icon::LockOpen
                },
            )
            .label(if locked {
                "收回小点"
            } else {
                "保持展开"
            })
            .selected(locked)
            .on_click(move |_, _, cx| {
                el.update(cx, |g, cx| {
                    g.dock_locked = !g.dock_locked;
                    cx.notify();
                })
            })
            .into_any_element()
        })
        .trailing(|_, _| {
            IconButton::new("dock-new", Icon::Plus)
                .label("新建")
                .into_any_element()
        })
        .on_change(move |i, _, cx| {
            let tab = pick[i];
            ec.update(cx, |g, cx| {
                g.dock_active = tab;
                cx.notify();
            })
        })
        .draggable(DockDrag, move |drag: &DockDrag, to, _, cx| {
            ed.update(cx, |g, cx| {
                let tab = g.dock_order.remove(drag.0);
                g.dock_order.insert(to, tab);
                cx.notify();
            })
        })
}
