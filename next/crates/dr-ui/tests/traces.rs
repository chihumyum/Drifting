//! The field controls drawn as sand traces (r1204): what is chosen shows
//! as a shape (a stamped seal, a circled word, a tick, a ticked box), and a
//! press says what the author asked for. The papers they lie on: the sheet
//! is the page with its elevation, a slip the paper token with a hairline
//! and no shadow, a share narrower.

use std::{cell::RefCell, rc::Rc};

use dr_ui::{
    components::{
        Choices, Leaf, LeafDay, Mount, Seal, TaskBox, Ticks,
        paper::{self, SLIP_SHARE},
    },
    theme::Theme,
};
use gpui::{
    Bounds, Context, InteractiveElement as _, IntoElement, Modifiers, ParentElement as _, Pixels,
    Render, SharedString, Styled as _, TestAppContext, VisualTestContext, Window, div, px,
};

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn bounds(cx: &mut VisualTestContext, selector: &str) -> Option<Bounds<Pixels>> {
    let selector: &'static str = Box::leak(selector.to_owned().into_boxed_str());
    cx.debug_bounds(selector)
}

fn press(cx: &mut VisualTestContext, selector: &str) {
    frame(cx);
    let at = bounds(cx, selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"))
        .center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    frame(cx);
    cx.simulate_click(at, Modifiers::none());
    frame(cx);
}

type Heard = Rc<RefCell<Vec<String>>>;

// ── Seal ────────────────────────────────────────────────────────────────

struct Toggle {
    on: bool,
    heard: Heard,
}

impl Render for Toggle {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (me, heard) = (cx.entity(), self.heard.clone());
        div()
            .size_full()
            .p(px(20.0))
            .child(
                Seal::new("seal", self.on, "禁术").on_change(move |on, _, cx| {
                    heard.borrow_mut().push(format!("{on}"));
                    me.update(cx, |t, cx| {
                        t.on = on;
                        cx.notify();
                    });
                }),
            )
    }
}

#[gpui::test]
fn a_seal_is_hollow_off_and_stamped_on(cx: &mut TestAppContext) {
    let heard: Heard = Rc::default();
    let h = heard.clone();
    let (_, cx) = cx.add_window_view(move |_, _| Toggle {
        on: false,
        heard: h,
    });
    frame(cx);
    assert!(bounds(cx, "seal-off").is_some(), "off: the hollow seal");
    assert!(bounds(cx, "seal-on").is_none());
    press(cx, "seal-off");
    assert_eq!(*heard.borrow(), ["true"]);
    assert!(bounds(cx, "seal-on").is_some(), "on: the stamped seal");
    press(cx, "seal-on");
    assert_eq!(*heard.borrow(), ["true", "false"]);
    assert!(bounds(cx, "seal-off").is_some());
}

// ── Choices and ticks ───────────────────────────────────────────────────

struct Pick {
    chosen: Option<usize>,
    ticked: Vec<bool>,
    heard: Heard,
}

impl Render for Pick {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let words = |xs: &[&str]| xs.iter().map(|x| SharedString::from(*x)).collect();
        let (me, heard) = (cx.entity(), self.heard.clone());
        let (me2, heard2) = (cx.entity(), self.heard.clone());
        div()
            .size_full()
            .p(px(20.0))
            .flex()
            .flex_col()
            .gap(px(20.0))
            .child(
                Choices::new("status", words(&["埋着", "提过", "收了"]), self.chosen).on_pick(
                    move |pick, _, cx| {
                        heard.borrow_mut().push(format!("pick {pick:?}"));
                        me.update(cx, |p, cx| {
                            p.chosen = pick;
                            cx.notify();
                        });
                    },
                ),
            )
            .child(
                Ticks::new(
                    "schools",
                    ["风", "林", "火"]
                        .iter()
                        .zip(&self.ticked)
                        .map(|(w, on)| (SharedString::from(*w), *on))
                        .collect(),
                )
                .on_toggle(move |ix, on, _, cx| {
                    heard2.borrow_mut().push(format!("tick {ix} {on}"));
                    me2.update(cx, |p, cx| {
                        p.ticked[ix] = on;
                        cx.notify();
                    });
                }),
            )
    }
}

#[gpui::test]
fn the_chosen_word_is_circled_and_pressing_it_again_clears_it(cx: &mut TestAppContext) {
    let heard: Heard = Rc::default();
    let h = heard.clone();
    let (_, cx) = cx.add_window_view(move |_, _| Pick {
        chosen: Some(1),
        ticked: vec![false; 3],
        heard: h,
    });
    frame(cx);
    // Every option is written out; only the chosen one is circled.
    assert!(bounds(cx, "status-option-0").is_some());
    assert!(bounds(cx, "status-option-2").is_some());
    assert!(bounds(cx, "status-option-1-chosen").is_some());
    assert!(bounds(cx, "status-option-0-chosen").is_none());
    assert!(bounds(cx, "status-option-2-chosen").is_none());
    press(cx, "status-option-2");
    assert_eq!(*heard.borrow(), ["pick Some(2)"]);
    assert!(bounds(cx, "status-option-2-chosen").is_some());
    assert!(bounds(cx, "status-option-1-chosen").is_none());
    // The circled word pressed again: nothing is chosen.
    press(cx, "status-option-2-chosen");
    assert_eq!(*heard.borrow(), ["pick Some(2)", "pick None"]);
    for ix in 0..3 {
        assert!(bounds(cx, &format!("status-option-{ix}-chosen")).is_none());
    }
}

#[gpui::test]
fn several_words_are_ticked_one_by_one(cx: &mut TestAppContext) {
    let heard: Heard = Rc::default();
    let h = heard.clone();
    let (_, cx) = cx.add_window_view(move |_, _| Pick {
        chosen: None,
        ticked: vec![true, false, false],
        heard: h,
    });
    frame(cx);
    assert!(bounds(cx, "schools-option-0-ticked").is_some());
    assert!(bounds(cx, "schools-option-1-ticked").is_none());
    press(cx, "schools-option-2");
    assert!(bounds(cx, "schools-option-2-ticked").is_some());
    assert!(
        bounds(cx, "schools-option-0-ticked").is_some(),
        "the first stays"
    );
    press(cx, "schools-option-0-ticked");
    assert_eq!(*heard.borrow(), ["tick 2 true", "tick 0 false"]);
    assert!(bounds(cx, "schools-option-0-ticked").is_none());
}

// ── Leaf, mount, task box ───────────────────────────────────────────────

struct Still {
    pressed: Heard,
    done: bool,
}

impl Render for Still {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (a, b) = (self.pressed.clone(), self.pressed.clone());
        let me = cx.entity();
        let day = LeafDay {
            year: 2024,
            month: 3,
            day: 1,
            weekday: "星期五".into(),
        };
        div()
            .size_full()
            .p(px(20.0))
            .flex()
            .flex_col()
            .gap(px(20.0))
            .child(
                Leaf::new("since", Some(day))
                    .on_press(move |_, _| a.borrow_mut().push("leaf".into())),
            )
            .child(Leaf::new("empty", None))
            .child(
                Mount::new("seal-image").on_press(move |_, _| b.borrow_mut().push("mount".into())),
            )
            .child(
                TaskBox::new("task", self.done, "完成").on_change(move |done, _, cx| {
                    me.update(cx, |s, cx| {
                        s.done = done;
                        cx.notify();
                    });
                }),
            )
    }
}

#[gpui::test]
fn a_date_is_a_leaf_a_picture_a_mount_and_a_task_a_box(cx: &mut TestAppContext) {
    let pressed: Heard = Rc::default();
    let p = pressed.clone();
    let (_, cx) = cx.add_window_view(move |_, _| Still {
        pressed: p,
        done: false,
    });
    frame(cx);
    let leaf = bounds(cx, "since-day").expect("a date's leaf");
    assert_eq!(leaf.size.width, px(dr_ui::components::traces::LEAF_WIDTH));
    assert!(bounds(cx, "empty-blank").is_some(), "no date: a blank leaf");
    let mount = bounds(cx, "seal-image-empty").expect("an empty mount");
    assert_eq!(mount.size.width, px(dr_ui::components::traces::MOUNT_W));
    assert_eq!(mount.size.height, px(dr_ui::components::traces::MOUNT_H));
    press(cx, "since-day");
    press(cx, "seal-image-empty");
    assert_eq!(*pressed.borrow(), ["leaf", "mount"]);
    assert!(bounds(cx, "task-todo").is_some());
    press(cx, "task-todo");
    assert!(bounds(cx, "task-done").is_some(), "pressed: the box ticked");
}

// ── Papers ──────────────────────────────────────────────────────────────

struct Desk;

impl Render for Desk {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        div()
            .w(px(720.0))
            .flex()
            .flex_col()
            .gap(px(paper::STACK_GAP))
            .child(div().debug_selector(|| "sheet".into()).child(paper::sheet(
                "the-sheet",
                &theme,
                div().h(px(100.0)),
            )))
            .child(paper::narrow(
                div().debug_selector(|| "slip".into()).child(paper::slip(
                    "the-slip",
                    &theme,
                    div().h(px(40.0)),
                )),
            ))
    }
}

#[gpui::test]
fn a_slip_is_a_share_narrower_than_the_sheet_and_centred(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Desk);
    frame(cx);
    let sheet = bounds(cx, "sheet").expect("the sheet");
    let slip = bounds(cx, "slip").expect("the slip");
    assert_eq!(sheet.size.width, px(720.0));
    assert_eq!(slip.size.width, px(720.0 * SLIP_SHARE));
    assert_eq!(
        slip.left() - sheet.left(),
        sheet.right() - slip.right(),
        "centred: sheet {sheet:?}, slip {slip:?}"
    );
    // What is written on the sheet sits inside its padding.
    assert_eq!(
        sheet.size.height,
        px(100.0 + paper::SHEET_PAD_TOP + paper::SHEET_PAD_BOTTOM)
    );
    // The slip's hairline is part of its box.
    assert_eq!(
        slip.size.height,
        px(40.0 + 2.0 * paper::SLIP_PAD_Y + 2.0 * dr_ui::tokens::surface::HAIRLINE)
    );
}

/// The sheet is raised by the page's elevation (an edge and a fall, as the
/// middle column's paper always had); a slip has no shadow and is told
/// apart by its paper token and hairline, not a colour of its own.
#[test]
fn the_sheet_is_raised_by_the_pages_elevation() {
    let p = dr_ui::tokens::Palette::LIGHT;
    let shadow = paper::sheet_shadow(&p);
    assert_eq!(shadow.len(), 2, "an edge and a fall");
    assert!(shadow.iter().all(|s| !s.inset));
    assert_eq!(shadow[0].spread_radius, px(1.0));
    assert_eq!(shadow[1].blur_radius, px(14.0));
    assert_ne!(p.page, p.paper, "the slip is a shade darker than the sheet");
}
