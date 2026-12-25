use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use dr_ui::{
    Appearance,
    fonts::Role,
    rich_text::{BlockStyle, ListKind, RichDoc, RichParagraph, RichSpan, SpanStyle, rich_text},
    theme::{Theme, force_appearance},
    tokens::{Palette, radius},
};
use gpui::{
    Background, Context, Corners, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, TestAppContext, VisualTestContext, Window, div,
    point, px, size,
};

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

/// Under GPUI's stand-in test font (6px advance per character at 10px),
/// `w(60px)` fits exactly 10 ideographs per row. A trailing `。` must hang on
/// the row instead of opening a new line, across plain paragraphs, styled runs,
/// and the 4..=60 length sweep.
#[gpui::test]
fn a_full_stop_never_opens_a_line_in_rich_text(cx: &mut TestAppContext) {
    struct Host {
        lengths: Vec<usize>,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let cell = |name: String| {
                div()
                    .w(px(60.0))
                    .text_size(px(10.0))
                    .line_height(px(20.0))
                    .debug_selector(move || name.clone())
            };

            let styled_stop = RichDoc {
                paragraphs: vec![RichParagraph::new(
                    BlockStyle::default(),
                    vec![
                        RichSpan::new(
                            "一二三四",
                            SpanStyle {
                                bold: true,
                                highlight: Some("yellow".into()),
                                ..SpanStyle::default()
                            },
                        ),
                        RichSpan::new(
                            "五六七",
                            SpanStyle {
                                entity: Some("e-1".into()),
                                ..SpanStyle::default()
                            },
                        ),
                        RichSpan::plain("八九十。"),
                    ],
                )],
            };

            let soft_break = RichDoc {
                paragraphs: vec![RichParagraph::plain("一二\u{2028}三四")],
            };

            let mut root = div()
                .size_full()
                .flex()
                .flex_col()
                .items_start()
                .child(cell("stop-10".into()).child(rich_text(
                    "rt-stop-10",
                    RichDoc::plain("一二三四五六七八九十。"),
                )))
                .child(cell("plain-11".into()).child(rich_text(
                    "rt-plain-11",
                    RichDoc::plain("一二三四五六七八九十甲"),
                )))
                .child(cell("styled-stop".into()).child(rich_text("rt-styled-stop", styled_stop)))
                .child(cell("soft-break".into()).child(rich_text("rt-soft-break", soft_break)));

            for &n in &self.lengths {
                let words = "一".repeat(n);
                let stopped = format!("{words}。");
                root = root
                    .child(
                        cell(format!("sweep-plain-{n}"))
                            .child(rich_text(format!("rt-p-{n}"), RichDoc::plain(words))),
                    )
                    .child(
                        cell(format!("sweep-stop-{n}"))
                            .child(rich_text(format!("rt-s-{n}"), RichDoc::plain(stopped))),
                    );
            }
            root
        }
    }

    let lengths: Vec<usize> = (4..=60).collect();
    let (_, cx) = cx.add_window_view(|_, _| Host {
        lengths: lengths.clone(),
    });
    cx.simulate_resize(size(px(320.0), px(14000.0)));
    draw(cx);

    let height = |cx: &mut VisualTestContext, name: &str| {
        let key: &'static str = Box::leak(name.to_owned().into_boxed_str());
        f32::from(
            cx.debug_bounds(key)
                .unwrap_or_else(|| panic!("bounds for {key}"))
                .size
                .height,
        )
    };

    assert_eq!(height(cx, "stop-10"), 20.0, "full stop hangs on row 1");
    assert_eq!(
        height(cx, "plain-11"),
        40.0,
        "11th ideograph wraps to row 2"
    );
    assert_eq!(
        height(cx, "styled-stop"),
        20.0,
        "full stop hangs across bold/highlight/entity runs"
    );
    assert_eq!(
        height(cx, "soft-break"),
        40.0,
        "U+2028 soft break opens a second row inside one paragraph"
    );

    let mut grew = Vec::new();
    for n in lengths {
        if height(cx, &format!("sweep-stop-{n}")) != height(cx, &format!("sweep-plain-{n}")) {
            grew.push(n);
        }
    }
    assert!(
        grew.is_empty(),
        "a full stop opened a line of its own after {grew:?} characters"
    );
}

#[gpui::test]
fn multi_style_inline_spans_render_in_light_and_dark_themes(cx: &mut TestAppContext) {
    cx.update(|cx| dr_ui::init(cx).unwrap());

    struct Host;

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let doc = RichDoc {
                paragraphs: vec![RichParagraph::new(
                    BlockStyle::default(),
                    vec![
                        RichSpan::new(
                            "粗体斜体下划线删除线",
                            SpanStyle {
                                bold: true,
                                italic: true,
                                underline: true,
                                strike: true,
                                ..SpanStyle::default()
                            },
                        ),
                        RichSpan::plain(" "),
                        RichSpan::new(
                            "inline_code()",
                            SpanStyle {
                                code: true,
                                ..SpanStyle::default()
                            },
                        ),
                        RichSpan::plain(" "),
                        RichSpan::new(
                            "默认高亮",
                            SpanStyle {
                                highlight: Some("".into()),
                                ..SpanStyle::default()
                            },
                        ),
                        RichSpan::new(
                            "琥珀",
                            SpanStyle {
                                highlight: Some("amber".into()),
                                ..SpanStyle::default()
                            },
                        ),
                        RichSpan::new(
                            "玫瑰",
                            SpanStyle {
                                highlight: Some("rose".into()),
                                ..SpanStyle::default()
                            },
                        ),
                        RichSpan::new(
                            "青翠",
                            SpanStyle {
                                highlight: Some("sage".into()),
                                ..SpanStyle::default()
                            },
                        ),
                        RichSpan::new(
                            "天蓝",
                            SpanStyle {
                                highlight: Some("sky".into()),
                                ..SpanStyle::default()
                            },
                        ),
                        RichSpan::new(
                            "薰衣草",
                            SpanStyle {
                                highlight: Some("lavender".into()),
                                ..SpanStyle::default()
                            },
                        ),
                        RichSpan::new(
                            "自定义",
                            SpanStyle {
                                highlight: Some("#fef08a".into()),
                                ..SpanStyle::default()
                            },
                        ),
                        RichSpan::plain("\u{2028}参考 "),
                        RichSpan::new(
                            "阿Q",
                            SpanStyle {
                                bold: true,
                                entity: Some("entry-aq".into()),
                                ..SpanStyle::default()
                            },
                        ),
                        RichSpan::plain(" 与 "),
                        RichSpan::new(
                            "资料链接",
                            SpanStyle {
                                link: Some("https://example.com/notes".into()),
                                ..SpanStyle::default()
                            },
                        ),
                    ],
                )],
            };

            div().size_full().child(
                div()
                    .w(px(180.0))
                    .debug_selector(|| "inline-box".into())
                    .child(
                        rich_text("multi-style", doc)
                            .font_role(Role::Ui)
                            .type_px(14.0, 22.0),
                    ),
            )
        }
    }

    let (_, cx) = cx.add_window_view(|_, _| Host);
    draw(cx);
    let light_h = cx.debug_bounds("inline-box").unwrap().size.height;
    assert!(
        light_h >= px(44.0),
        "wrapped multi-style paragraph with soft break should span multiple rows, got {light_h:?}"
    );

    cx.update(|_, cx| force_appearance(Some(Appearance::Dark), cx));
    draw(cx);
    let dark_h = cx.debug_bounds("inline-box").unwrap().size.height;
    assert_eq!(light_h, dark_h);
}

#[gpui::test]
fn entity_and_web_link_clicks_fire_callbacks_and_stop_propagation(cx: &mut TestAppContext) {
    cx.update(|cx| dr_ui::init(cx).unwrap());

    struct Host {
        opened_entities: Rc<RefCell<Vec<String>>>,
        opened_urls: Rc<RefCell<Vec<String>>>,
        card_clicks: Rc<Cell<usize>>,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let entities = self.opened_entities.clone();
            let urls = self.opened_urls.clone();
            let card_clicks = self.card_clicks.clone();

            let doc = RichDoc {
                paragraphs: vec![
                    RichParagraph::new(
                        BlockStyle::default(),
                        vec![
                            RichSpan::new(
                                "阿Q正传",
                                SpanStyle {
                                    bold: true,
                                    entity: Some("entry-aq".into()),
                                    ..SpanStyle::default()
                                },
                            ),
                            RichSpan::plain(" 提及此处"),
                        ],
                    ),
                    RichParagraph::new(
                        BlockStyle::default(),
                        vec![
                            RichSpan::new(
                                "外部参考资料",
                                SpanStyle {
                                    link: Some("https://example.com/ref".into()),
                                    ..SpanStyle::default()
                                },
                            ),
                            RichSpan::plain(" 见附录"),
                        ],
                    ),
                    RichParagraph::plain("纯文本行点击应冒泡给卡片"),
                ],
            };

            div().size_full().child(
                div()
                    .id("parent-card")
                    .debug_selector(|| "parent-card".into())
                    .w(px(260.0))
                    .text_size(px(14.0))
                    .line_height(px(22.0))
                    .on_click(move |_, _, _| {
                        card_clicks.set(card_clicks.get() + 1);
                    })
                    .child(
                        rich_text("card-rich-body", doc)
                            .on_open_entity(move |id, _, _| {
                                entities.borrow_mut().push(id.to_string());
                            })
                            .on_open_url(move |url, _, _| {
                                urls.borrow_mut().push(url.to_string());
                            }),
                    ),
            )
        }
    }

    let (host, cx) = cx.add_window_view(|_, _| Host {
        opened_entities: Rc::default(),
        opened_urls: Rc::default(),
        card_clicks: Rc::new(Cell::new(0)),
    });
    cx.update(|window, _| window.activate_window());
    draw(cx);

    let card = cx.debug_bounds("parent-card").unwrap();

    cx.simulate_click(
        point(card.left() + px(12.0), card.top() + px(11.0)),
        gpui::Modifiers::default(),
    );
    draw(cx);
    assert_eq!(
        host.read_with(cx, |h, _| h.opened_entities.borrow().clone()),
        ["entry-aq"]
    );
    assert!(host.read_with(cx, |h, _| h.opened_urls.borrow().is_empty()));
    assert_eq!(
        host.read_with(cx, |h, _| h.card_clicks.get()),
        0,
        "entity link click must stop propagation to parent card"
    );

    cx.simulate_click(
        point(card.left() + px(12.0), card.top() + px(38.0)),
        gpui::Modifiers::default(),
    );
    draw(cx);
    assert_eq!(
        host.read_with(cx, |h, _| h.opened_urls.borrow().clone()),
        ["https://example.com/ref"]
    );
    assert_eq!(
        host.read_with(cx, |h, _| h.card_clicks.get()),
        0,
        "web link click must stop propagation to parent card"
    );

    cx.simulate_mouse_down(
        point(card.left() + px(12.0), card.top() + px(11.0)),
        gpui::MouseButton::Left,
        gpui::Modifiers::default(),
    );
    cx.simulate_mouse_move(
        point(card.left() + px(12.0), card.top() + px(66.0)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::default(),
    );
    cx.simulate_mouse_up(
        point(card.left() + px(12.0), card.top() + px(66.0)),
        gpui::MouseButton::Left,
        gpui::Modifiers::default(),
    );
    draw(cx);
    assert_eq!(
        host.read_with(cx, |h, _| h.opened_entities.borrow().len()),
        1,
        "dragging off a pressed entity link must not open it"
    );
    assert_eq!(
        host.read_with(cx, |h, _| h.card_clicks.get()),
        0,
        "dragging off a pressed entity link must not trigger parent card click"
    );

    cx.simulate_click(
        point(card.left() + px(12.0), card.top() + px(66.0)),
        gpui::Modifiers::default(),
    );
    draw(cx);
    assert_eq!(
        host.read_with(cx, |h, _| h.card_clicks.get()),
        1,
        "clicking plain text inside rich_text should bubble to parent card"
    );
    assert_eq!(
        host.read_with(cx, |h, _| h.opened_entities.borrow().len()),
        1
    );
    assert_eq!(host.read_with(cx, |h, _| h.opened_urls.borrow().len()), 1);
}

#[gpui::test]
fn multi_paragraph_blockquote_lists_and_tasks_render_with_clean_layout(cx: &mut TestAppContext) {
    cx.update(|cx| dr_ui::init(cx).unwrap());

    struct Host;

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let single = RichDoc::plain("单段基线");
            let full = RichDoc {
                paragraphs: vec![
                    RichParagraph::plain("开场说明：以下是审校要点。"),
                    RichParagraph::new(
                        BlockStyle {
                            quote: true,
                            ..BlockStyle::default()
                        },
                        vec![RichSpan::plain("第一段软底色引用，绝不使用左侧竖线。")],
                    ),
                    RichParagraph::new(
                        BlockStyle {
                            quote: true,
                            ..BlockStyle::default()
                        },
                        vec![RichSpan::plain("紧邻的第二段引用合为同一块软底色。")],
                    ),
                    RichParagraph::new(
                        BlockStyle {
                            list: Some(ListKind::Bullet),
                            list_level: 0,
                            ..BlockStyle::default()
                        },
                        vec![RichSpan::plain("无序一级条目")],
                    ),
                    RichParagraph::new(
                        BlockStyle {
                            list: Some(ListKind::Bullet),
                            list_level: 1,
                            ..BlockStyle::default()
                        },
                        vec![RichSpan::plain("无序二级空心圆点")],
                    ),
                    RichParagraph::new(
                        BlockStyle {
                            list: Some(ListKind::Bullet),
                            list_level: 2,
                            ..BlockStyle::default()
                        },
                        vec![RichSpan::plain("无序三级小方块")],
                    ),
                    RichParagraph::new(
                        BlockStyle {
                            list: Some(ListKind::Ordered),
                            list_level: 0,
                            ..BlockStyle::default()
                        },
                        vec![RichSpan::plain("有序第一项，换行时应保持悬挂缩进对齐")],
                    ),
                    RichParagraph::new(
                        BlockStyle {
                            list: Some(ListKind::Ordered),
                            list_level: 1,
                            ..BlockStyle::default()
                        },
                        vec![RichSpan::plain("嵌套有序子项 1.")],
                    ),
                    RichParagraph::new(
                        BlockStyle {
                            list: Some(ListKind::Ordered),
                            list_level: 0,
                            ..BlockStyle::default()
                        },
                        vec![RichSpan::plain("有序第二项，外层继续顺排")],
                    ),
                    RichParagraph::new(
                        BlockStyle {
                            list: Some(ListKind::Task),
                            checked: false,
                            ..BlockStyle::default()
                        },
                        vec![RichSpan::plain("待核对人物出场时间线")],
                    ),
                    RichParagraph::new(
                        BlockStyle {
                            list: Some(ListKind::Task),
                            checked: true,
                            ..BlockStyle::default()
                        },
                        vec![RichSpan::plain("已核对第一章地名")],
                    ),
                    RichParagraph::new(
                        BlockStyle {
                            indent: 2,
                            ..BlockStyle::default()
                        },
                        vec![RichSpan::plain("缩进两级附注")],
                    ),
                ],
            };

            div()
                .size_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .w(px(240.0))
                        .text_size(px(14.0))
                        .line_height(px(22.0))
                        .debug_selector(|| "single-doc".into())
                        .child(rich_text("single", single)),
                )
                .child(
                    div()
                        .w(px(240.0))
                        .text_size(px(14.0))
                        .line_height(px(22.0))
                        .debug_selector(|| "full-doc".into())
                        .child(rich_text("full", full)),
                )
        }
    }

    let (_, cx) = cx.add_window_view(|_, _| Host);
    cx.simulate_resize(size(px(400.0), px(1200.0)));
    draw(cx);

    let single_h = cx.debug_bounds("single-doc").unwrap().size.height;
    let full_h = cx.debug_bounds("full-doc").unwrap().size.height;
    assert_eq!(single_h, px(22.0));
    assert!(
        full_h > single_h * 12.0,
        "expected full multi-block doc ({full_h:?}) to exceed 12 bare lines"
    );

    cx.update(|_, cx| force_appearance(Some(Appearance::Dark), cx));
    draw(cx);
    assert_eq!(cx.debug_bounds("full-doc").unwrap().size.height, full_h);
}

#[gpui::test]
fn unhandled_entity_and_unsafe_url_propagate_clicks_and_skip_underlines(cx: &mut TestAppContext) {
    cx.update(|cx| dr_ui::init(cx).unwrap());

    struct Host {
        card_clicks: Rc<Cell<usize>>,
        mixed_card_clicks: Rc<Cell<usize>>,
        opened_urls: Rc<RefCell<Vec<String>>>,
        show_mixed_card: bool,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let card_clicks = self.card_clicks.clone();
            let mixed_card_clicks = self.mixed_card_clicks.clone();
            let urls = self.opened_urls.clone();

            let unhandled_doc = RichDoc {
                paragraphs: vec![
                    RichParagraph::new(
                        BlockStyle::default(),
                        vec![RichSpan::new(
                            "阿Q正传",
                            SpanStyle {
                                entity: Some("entry-aq".into()),
                                underline: true,
                                ..SpanStyle::default()
                            },
                        )],
                    ),
                    RichParagraph::new(
                        BlockStyle::default(),
                        vec![RichSpan::new(
                            "危险脚本链接",
                            SpanStyle {
                                link: Some("javascript:alert(1)".into()),
                                ..SpanStyle::default()
                            },
                        )],
                    ),
                ],
            };

            let mut root = div().size_full().flex().flex_col().child(
                div()
                    .id("unhandled-card")
                    .debug_selector(|| "unhandled-card".into())
                    .w(px(260.0))
                    .text_size(px(14.0))
                    .line_height(px(22.0))
                    .on_click(move |_, _, _| {
                        card_clicks.set(card_clicks.get() + 1);
                    })
                    .child(rich_text("unhandled-rich", unhandled_doc)),
            );

            if self.show_mixed_card {
                let mixed_doc = RichDoc {
                    paragraphs: vec![
                        RichParagraph::new(
                            BlockStyle::default(),
                            vec![RichSpan::new(
                                "阿Q正传",
                                SpanStyle {
                                    entity: Some("entry-aq".into()),
                                    ..SpanStyle::default()
                                },
                            )],
                        ),
                        RichParagraph::new(
                            BlockStyle::default(),
                            vec![RichSpan::new(
                                "外部参考资料",
                                SpanStyle {
                                    link: Some("https://example.com/safe".into()),
                                    ..SpanStyle::default()
                                },
                            )],
                        ),
                    ],
                };
                root = root.child(
                    div()
                        .id("mixed-card")
                        .debug_selector(|| "mixed-card".into())
                        .w(px(260.0))
                        .text_size(px(14.0))
                        .line_height(px(22.0))
                        .on_click(move |_, _, _| {
                            mixed_card_clicks.set(mixed_card_clicks.get() + 1);
                        })
                        .child(
                            rich_text("mixed-rich", mixed_doc).on_open_url(move |url, _, _| {
                                urls.borrow_mut().push(url.to_string());
                            }),
                        ),
                );
            }

            root
        }
    }

    let (host, vcx) = cx.add_window_view(|_, _| Host {
        card_clicks: Rc::new(Cell::new(0)),
        mixed_card_clicks: Rc::new(Cell::new(0)),
        opened_urls: Rc::default(),
        show_mixed_card: false,
    });
    vcx.update(|window, _| window.activate_window());
    draw(vcx);

    let underlines = vcx.update(|window, _| window.painted_underlines());
    assert!(
        underlines.is_empty(),
        "underlined entity link and unhandled unsafe URL must paint no underline primitives, got {}",
        underlines.len()
    );

    let card = vcx.debug_bounds("unhandled-card").unwrap();

    vcx.simulate_click(
        point(card.left() + px(12.0), card.top() + px(11.0)),
        gpui::Modifiers::default(),
    );
    draw(vcx);
    assert_eq!(
        host.read_with(vcx, |h, _| h.card_clicks.get()),
        1,
        "entity link with no on_open_entity must propagate clicks to parent container"
    );

    vcx.simulate_click(
        point(card.left() + px(12.0), card.top() + px(38.0)),
        gpui::Modifiers::default(),
    );
    draw(vcx);
    assert_eq!(
        host.read_with(vcx, |h, _| h.card_clicks.get()),
        2,
        "unsafe URL with no on_open_url must propagate clicks to parent container"
    );
    assert_eq!(vcx.opened_url(), None);

    host.update(vcx, |h, cx| {
        h.show_mixed_card = true;
        cx.notify();
    });
    draw(vcx);

    let underlines = vcx.update(|window, _| window.painted_underlines());
    assert_eq!(
        underlines.len(),
        1,
        "safe clickable URL must paint its underline primitive"
    );

    let mixed = vcx.debug_bounds("mixed-card").unwrap();
    vcx.simulate_click(
        point(mixed.left() + px(12.0), mixed.top() + px(11.0)),
        gpui::Modifiers::default(),
    );
    draw(vcx);
    assert_eq!(
        host.read_with(vcx, |h, _| h.mixed_card_clicks.get()),
        1,
        "entity link with no on_open_entity must propagate even when a sibling URL is interactive"
    );
    assert!(host.read_with(vcx, |h, _| h.opened_urls.borrow().is_empty()));

    vcx.simulate_click(
        point(mixed.left() + px(12.0), mixed.top() + px(38.0)),
        gpui::Modifiers::default(),
    );
    draw(vcx);
    assert_eq!(
        host.read_with(vcx, |h, _| h.opened_urls.borrow().clone()),
        ["https://example.com/safe"]
    );
    assert_eq!(
        host.read_with(vcx, |h, _| h.mixed_card_clicks.get()),
        1,
        "clickable URL must stop propagation to parent container"
    );
}

#[gpui::test]
fn font_family_and_paragraph_spacing_preserve_hang_links_and_themes(cx: &mut TestAppContext) {
    cx.update(|cx| dr_ui::init(cx).unwrap());

    struct Host {
        opened_entities: Rc<RefCell<Vec<String>>>,
        card_clicks: Rc<Cell<usize>>,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let entities = self.opened_entities.clone();
            let card_clicks = self.card_clicks.clone();

            let two_paras = RichDoc {
                paragraphs: vec![
                    RichParagraph::plain("段落一"),
                    RichParagraph::plain("段落二"),
                ],
            };
            let two_bullets = RichDoc {
                paragraphs: vec![
                    RichParagraph::new(
                        BlockStyle {
                            list: Some(ListKind::Bullet),
                            ..BlockStyle::default()
                        },
                        vec![RichSpan::plain("列表项一")],
                    ),
                    RichParagraph::new(
                        BlockStyle {
                            list: Some(ListKind::Bullet),
                            ..BlockStyle::default()
                        },
                        vec![RichSpan::plain("列表项二")],
                    ),
                ],
            };
            let two_quotes = RichDoc {
                paragraphs: vec![
                    RichParagraph::new(
                        BlockStyle {
                            quote: true,
                            ..BlockStyle::default()
                        },
                        vec![RichSpan::plain("引用段一")],
                    ),
                    RichParagraph::new(
                        BlockStyle {
                            quote: true,
                            ..BlockStyle::default()
                        },
                        vec![RichSpan::plain("引用段二")],
                    ),
                ],
            };
            let linked_doc = RichDoc {
                paragraphs: vec![
                    RichParagraph::plain("第一段纯文本"),
                    RichParagraph::new(
                        BlockStyle::default(),
                        vec![
                            RichSpan::new(
                                "阿Q正传",
                                SpanStyle {
                                    bold: true,
                                    entity: Some("entry-aq".into()),
                                    ..SpanStyle::default()
                                },
                            ),
                            RichSpan::plain(" 提及此处"),
                        ],
                    ),
                ],
            };

            div()
                .size_full()
                .flex()
                .flex_col()
                .items_start()
                .child(
                    div()
                        .w(px(260.0))
                        .debug_selector(|| "gap-default".into())
                        .child(rich_text("rt-gap-default", two_paras.clone()).type_px(16.0, 24.0)),
                )
                .child(
                    div()
                        .w(px(260.0))
                        .debug_selector(|| "gap-1em".into())
                        .child(
                            rich_text("rt-gap-1em", two_paras.clone())
                                .font_role(Role::Prose)
                                .font_family("Custom Prose Serif")
                                .type_px(16.0, 24.0)
                                .paragraph_spacing(1.0),
                        ),
                )
                .child(
                    div()
                        .w(px(260.0))
                        .debug_selector(|| "gap-zero".into())
                        .child(
                            rich_text("rt-gap-zero", two_paras.clone())
                                .type_px(16.0, 24.0)
                                .paragraph_spacing(0.0),
                        ),
                )
                .child(
                    div()
                        .w(px(260.0))
                        .debug_selector(|| "gap-neg".into())
                        .child(
                            rich_text("rt-gap-neg", two_paras)
                                .type_px(16.0, 24.0)
                                .paragraph_spacing(-0.5),
                        ),
                )
                .child(
                    div()
                        .w(px(260.0))
                        .debug_selector(|| "gap-list-1em".into())
                        .child(
                            rich_text("rt-gap-list-1em", two_bullets)
                                .font_family("Custom Prose Serif")
                                .type_px(16.0, 24.0)
                                .paragraph_spacing(1.0),
                        ),
                )
                .child(
                    div()
                        .w(px(260.0))
                        .debug_selector(|| "gap-quote-default".into())
                        .child(
                            rich_text("rt-gap-quote-default", two_quotes.clone())
                                .type_px(16.0, 24.0),
                        ),
                )
                .child(
                    div()
                        .w(px(260.0))
                        .debug_selector(|| "gap-quote-1em".into())
                        .child(
                            rich_text("rt-gap-quote-1em", two_quotes)
                                .font_family("Custom Prose Serif")
                                .type_px(16.0, 24.0)
                                .paragraph_spacing(1.0),
                        ),
                )
                .child(
                    div()
                        .w(px(60.0))
                        .debug_selector(|| "custom-hang-10".into())
                        .child(
                            rich_text(
                                "rt-custom-hang-10",
                                RichDoc::plain("一二三四五六七八九十。"),
                            )
                            .font_role(Role::Prose)
                            .font_family("Custom Prose Serif")
                            .type_px(10.0, 20.0)
                            .paragraph_spacing(1.0),
                        ),
                )
                .child(
                    div()
                        .w(px(60.0))
                        .debug_selector(|| "custom-wrap-11".into())
                        .child(
                            rich_text(
                                "rt-custom-wrap-11",
                                RichDoc::plain("一二三四五六七八九十甲"),
                            )
                            .font_role(Role::Prose)
                            .font_family("Custom Prose Serif")
                            .type_px(10.0, 20.0)
                            .paragraph_spacing(1.0),
                        ),
                )
                .child(
                    div()
                        .id("spaced-card")
                        .debug_selector(|| "spaced-card".into())
                        .w(px(260.0))
                        .on_click(move |_, _, _| {
                            card_clicks.set(card_clicks.get() + 1);
                        })
                        .child(
                            rich_text("rt-spaced-card", linked_doc)
                                .font_role(Role::Prose)
                                .font_family("Custom Prose Serif")
                                .type_px(16.0, 24.0)
                                .paragraph_spacing(1.0)
                                .on_open_entity(move |id, _, _| {
                                    entities.borrow_mut().push(id.to_string());
                                }),
                        ),
                )
        }
    }

    let (host, vcx) = cx.add_window_view(|_, _| Host {
        opened_entities: Rc::default(),
        card_clicks: Rc::new(Cell::new(0)),
    });
    vcx.simulate_resize(size(px(360.0), px(1200.0)));
    vcx.update(|window, _| window.activate_window());
    draw(vcx);

    let h = |vcx: &mut VisualTestContext, sel: &'static str| {
        f32::from(vcx.debug_bounds(sel).expect(sel).size.height)
    };

    assert_eq!(h(vcx, "gap-default"), 54.0);
    assert_eq!(h(vcx, "gap-1em"), 64.0);
    assert_eq!(h(vcx, "gap-zero"), 48.0);
    assert_eq!(h(vcx, "gap-neg"), 48.0);

    assert_eq!(h(vcx, "gap-list-1em"), 50.0);

    assert_eq!(h(vcx, "gap-quote-default"), 64.0);
    assert_eq!(h(vcx, "gap-quote-1em"), 76.0);

    assert_eq!(h(vcx, "custom-hang-10"), 20.0);
    assert_eq!(h(vcx, "custom-wrap-11"), 40.0);

    let card = vcx.debug_bounds("spaced-card").unwrap();
    assert_eq!(f32::from(card.size.height), 64.0);
    vcx.simulate_click(
        point(card.left() + px(12.0), card.top() + px(52.0)),
        gpui::Modifiers::default(),
    );
    draw(vcx);
    assert_eq!(
        host.read_with(vcx, |h, _| h.opened_entities.borrow().clone()),
        ["entry-aq"]
    );
    assert_eq!(host.read_with(vcx, |h, _| h.card_clicks.get()), 0);

    vcx.simulate_click(
        point(card.left() + px(12.0), card.top() + px(12.0)),
        gpui::Modifiers::default(),
    );
    draw(vcx);
    assert_eq!(host.read_with(vcx, |h, _| h.card_clicks.get()), 1);

    vcx.update(|_, cx| force_appearance(Some(Appearance::Dark), cx));
    draw(vcx);
    assert_eq!(h(vcx, "gap-1em"), 64.0);
    assert_eq!(h(vcx, "gap-list-1em"), 50.0);
    assert_eq!(h(vcx, "gap-quote-1em"), 76.0);
    assert_eq!(h(vcx, "custom-hang-10"), 20.0);
}

#[gpui::test]
fn entry_prose_block_and_inline_styling_matches_palette_in_light_and_dark(cx: &mut TestAppContext) {
    cx.update(|cx| dr_ui::init(cx).unwrap());

    struct Host;

    impl Render for Host {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let p = Theme::of(window, cx).palette;
            let doc = RichDoc {
                paragraphs: vec![
                    RichParagraph::new(
                        BlockStyle {
                            quote: true,
                            ..BlockStyle::default()
                        },
                        vec![RichSpan::plain("软底色引用，与正文引用保持一致")],
                    ),
                    RichParagraph::new(
                        BlockStyle::default(),
                        vec![
                            RichSpan::plain("行内代码 "),
                            RichSpan::new(
                                "inline_code()",
                                SpanStyle {
                                    code: true,
                                    ..SpanStyle::default()
                                },
                            ),
                        ],
                    ),
                    RichParagraph::new(
                        BlockStyle {
                            list: Some(ListKind::Bullet),
                            list_level: 0,
                            ..BlockStyle::default()
                        },
                        vec![RichSpan::plain("无序列表标记")],
                    ),
                    RichParagraph::new(
                        BlockStyle {
                            list: Some(ListKind::Ordered),
                            list_level: 0,
                            ..BlockStyle::default()
                        },
                        vec![RichSpan::plain("有序列表标记")],
                    ),
                    RichParagraph::new(
                        BlockStyle {
                            list: Some(ListKind::Task),
                            checked: false,
                            ..BlockStyle::default()
                        },
                        vec![RichSpan::plain("未完成任务")],
                    ),
                    RichParagraph::new(
                        BlockStyle {
                            list: Some(ListKind::Task),
                            checked: true,
                            ..BlockStyle::default()
                        },
                        vec![RichSpan::plain("已完成任务")],
                    ),
                ],
            };

            div().size_full().child(
                div()
                    .w(px(280.0))
                    .debug_selector(|| "prose-aligned".into())
                    .child(
                        rich_text("rt-prose-aligned", doc)
                            .font_role(Role::Prose)
                            .type_px(16.0, 24.0)
                            .text_color(p.ink(1).solid())
                            .paragraph_spacing(0.75),
                    ),
            )
        }
    }

    let (_, vcx) = cx.add_window_view(|_, _| Host);
    vcx.simulate_resize(size(px(360.0), px(800.0)));

    let assert_palette_quads = |vcx: &mut VisualTestContext, p: &Palette| {
        draw(vcx);
        let (scale, quads) =
            vcx.update(|window, _| (window.scale_factor(), window.painted_quads()));
        let expected_quote_bg = Background::from(p.desk.alpha(if p.dark { 0.7 } else { 0.5 }));
        let expected_quote_radius = Corners::all(px(radius::MD).scale(scale));
        let expected_code_bg = Background::from(p.desk.solid());
        let expected_list_bg = Background::from(p.ink(2).solid());

        // GPUI paints a rounded box as its plain middle and, around it,
        // strips shaded as the whole box: the corners are on the strips.
        let quote: Vec<_> = quads
            .iter()
            .filter(|q| q.background == expected_quote_bg)
            .collect();
        assert!(
            !quote.is_empty(),
            "missing blockquote wash quad (dark={}): expected {expected_quote_bg:?}",
            p.dark
        );
        assert!(
            quote
                .iter()
                .any(|q| q.corner_radii == expected_quote_radius),
            "blockquote should use radius::MD (dark={}): {quote:?}",
            p.dark
        );
        assert!(
            quote
                .iter()
                .all(|q| q.border_widths == gpui::Edges::all(gpui::ScaledPixels(0.0))),
            "blockquote must stay a soft wash with no border/accent bar (dark={})",
            p.dark
        );

        assert!(
            quads.iter().any(|q| q.background == expected_code_bg),
            "missing inline code wash quad matching palette.desk.solid() (dark={})",
            p.dark
        );
        assert!(
            quads.iter().any(|q| q.background == expected_list_bg),
            "missing bullet list marker quad matching palette.ink(2).solid() (dark={})",
            p.dark
        );
    };

    assert_palette_quads(vcx, &Palette::LIGHT);
    let light_h = vcx.debug_bounds("prose-aligned").unwrap().size.height;

    vcx.update(|_, cx| force_appearance(Some(Appearance::Dark), cx));
    assert_palette_quads(vcx, &Palette::DARK);
    let dark_h = vcx.debug_bounds("prose-aligned").unwrap().size.height;
    assert_eq!(light_h, dark_h);
}
