//! Opt-in bounded selects let v3's author-sized inventories reach their end.
use dr_ui::{
    components::{Choice, Dialog, Select},
    sand::Icon,
};
use gpui::{
    Context, InteractiveElement as _, IntoElement, Modifiers, ParentElement as _, Render,
    ScrollDelta, ScrollEvent, Styled as _, TestAppContext, VisualTestContext, Window, div, point,
    px, size,
};
use std::{cell::Cell, rc::Rc};
struct Host {
    chosen: Rc<Cell<Option<usize>>>,
}
impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let chosen = self.chosen.clone();
        div().size_full().child(
            Select::new(
                "many",
                (0..100)
                    .map(|n| Choice::plain(format!("Choice {n}")))
                    .collect(),
                0,
            )
            .force_open(true)
            .max_menu_height(180.0)
            .on_change(move |i, _, _| chosen.set(Some(i))),
        )
    }
}
fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|w, cx| {
        w.simulate_next_frame(cx);
        w.draw(cx).clear(cx);
    });
}
#[gpui::test]
fn bounded_menu_scrolls_to_the_last_choice(cx: &mut TestAppContext) {
    let chosen = Rc::new(Cell::new(None));
    let result = chosen.clone();
    let (_, cx) = cx.add_window_view(move |_, _| Host { chosen });
    cx.simulate_resize(size(px(600.), px(500.)));
    for _ in 0..3 {
        draw(cx);
    }
    let bounds = cx.debug_bounds("select-choice-scroll").unwrap();
    assert!(bounds.size.height <= px(180.));
    assert!(bounds.bottom() <= px(500.));
    cx.simulate_mouse_move(bounds.center(), None, Modifiers::default());
    cx.simulate_event(ScrollEvent {
        position: bounds.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-20_000.))),
        ..Default::default()
    });
    draw(cx);
    cx.simulate_click(
        point(bounds.center().x, bounds.bottom() - px(24.)),
        Modifiers::default(),
    );
    draw(cx);
    assert_eq!(result.get(), Some(99));
}

gpui::actions!(select_test, [Leave]);

/// The page the select is on closes by Esc, as settings does.
struct PageHost {
    chosen: Rc<Cell<Option<usize>>>,
    left: Rc<Cell<usize>>,
}
impl Render for PageHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (chosen, left) = (self.chosen.clone(), self.left.clone());
        div()
            .size_full()
            .key_context("Page")
            .on_action(move |_: &Leave, _, _| left.set(left.get() + 1))
            .child(
                Select::new(
                    "fonts",
                    (0..274)
                        .map(|n| Choice::plain(format!("Face {n}")))
                        .collect(),
                    0,
                )
                .nothing_found("Nothing")
                .on_change(move |i, _, _| chosen.set(Some(i))),
            )
    }
}

/// SET-020: the list of the system's fonts ran past the window's foot and
/// did not scroll; the keys walked on out of sight. SET-005: Esc in it
/// closed the settings page under it.
#[gpui::test]
fn a_long_list_is_walked_searched_and_put_away_by_itself(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.bind_keys(dr_ui::input::field::bindings());
        cx.bind_keys(dr_ui::components::select::key_bindings());
        cx.bind_keys([gpui::KeyBinding::new("escape", Leave, Some("Page"))]);
    });
    let (chosen, left) = (Rc::new(Cell::new(None)), Rc::new(Cell::new(0)));
    let (picked, gone) = (chosen.clone(), left.clone());
    let (_, cx) = cx.add_window_view(move |_, _| PageHost { chosen, left });
    cx.simulate_resize(size(px(600.), px(500.)));
    cx.update(|window, _| window.activate_window());
    let open = |cx: &mut VisualTestContext| {
        let trigger = cx.debug_bounds("fonts").unwrap();
        cx.simulate_click(trigger.center(), Modifiers::default());
        for _ in 0..3 {
            draw(cx);
        }
    };
    draw(cx);
    draw(cx);
    open(cx);
    let list = cx.debug_bounds("select-choice-scroll").unwrap();
    assert!(list.bottom() <= px(500.), "{list:?}");
    // The search field has the keys at once.
    cx.simulate_input("face 27");
    draw(cx);
    cx.simulate_keystrokes("down enter");
    draw(cx);
    assert_eq!(picked.take(), Some(270));
    assert!(cx.debug_bounds("select-choice-scroll").is_none());

    open(cx);
    for _ in 0..30 {
        cx.simulate_keystrokes("down");
        draw(cx);
    }
    let row = cx.debug_bounds("fonts-choice-30").unwrap();
    assert!(
        list.contains(&row.center()),
        "the list follows the keys: {row:?}"
    );
    cx.simulate_input("nowhere");
    draw(cx);
    assert!(cx.debug_bounds("select-nothing").is_some());
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(cx.debug_bounds("select-choice-scroll").is_none());
    assert_eq!(gone.get(), 0, "Esc put away the list alone");
    cx.simulate_keystrokes("escape");
    assert_eq!(gone.get(), 1, "and with it away, it is the page's");
    // A press on the select puts it away again.
    open(cx);
    open(cx);
    assert!(cx.debug_bounds("select-choice-scroll").is_none());
}

struct DialogHost {
    chosen: Rc<Cell<Option<usize>>>,
    dismissed: Rc<Cell<bool>>,
}
impl Render for DialogHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let chosen = self.chosen.clone();
        let dismissed = self.dismissed.clone();
        div().size_full().child(
            Dialog::new("dlg", "Modal")
                .on_close(move |_, _| dismissed.set(true))
                .body(
                    Select::new(
                        "in-dlg",
                        (0..8).map(|n| Choice::plain(format!("Row {n}"))).collect(),
                        0,
                    )
                    .in_dialog()
                    .max_menu_height(260.0)
                    .on_change(move |i, _, _| chosen.set(Some(i))),
                ),
        )
    }
}

#[gpui::test]
fn in_dialog_select_floats_above_dialog_and_mist(cx: &mut TestAppContext) {
    let chosen = Rc::new(Cell::new(None));
    let dismissed = Rc::new(Cell::new(false));
    let (res, closed) = (chosen.clone(), dismissed.clone());
    let (_, cx) = cx.add_window_view(move |_, _| DialogHost { chosen, dismissed });
    cx.simulate_resize(size(px(800.), px(600.)));
    for _ in 0..3 {
        draw(cx);
    }
    let trigger = cx.debug_bounds("in-dlg").unwrap();
    cx.simulate_click(trigger.center(), Modifiers::default());
    for _ in 0..3 {
        draw(cx);
    }
    // Click near the bottom of the open choice list (past the compact dialog card, over mist).
    let list = cx.debug_bounds("select-choice-scroll").unwrap();
    cx.simulate_click(
        point(list.center().x, list.bottom() - px(18.)),
        Modifiers::default(),
    );
    draw(cx);
    assert_eq!(res.get(), Some(7));
    assert!(!closed.get(), "clicking a choice must not trigger on_mist");
}

/// A field's values and a template's levels are words, not things: their
/// trigger draws the name and the one fold at its end, no mark before it
/// (it used to draw a chevron there too, so the trigger read "v Alias v").
struct MarkHost;
impl Render for MarkHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(Select::new(
                "words",
                vec![Choice::plain("Alias"), Choice::plain("Long text")],
                0,
            ))
            .child(Select::new(
                "things",
                vec![Choice::new(Icon::Layers, "Chapter")],
                0,
            ))
    }
}

#[gpui::test]
fn plain_choices_draw_no_mark_before_the_name(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| MarkHost);
    cx.simulate_resize(size(px(600.), px(400.)));
    draw(cx);
    assert!(cx.debug_bounds("words").is_some());
    assert!(cx.debug_bounds("words-mark").is_none());
    assert!(cx.debug_bounds("things-mark").is_some());
}

/// A long choice on a setting's line, as settings lays it out.
struct LongHost;
impl Render for LongHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().px(px(32.0)).flex().flex_col().child(
            div().min_w_0().flex().flex_col().items_start().child(
                div()
                    .max_w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .child(Select::new(
                        "long",
                        vec![Choice::new(
                            Icon::Thinking,
                            "The model chosen before is not in this list any more; choose another",
                        )],
                        0,
                    )),
            ),
        )
    }
}

#[gpui::test]
fn a_long_choice_is_cut_short_at_the_side(cx: &mut TestAppContext) {
    for phone in [true, false] {
        cx.update(|cx| dr_ui::touch::set_phone(phone, cx));
        let (_, cx) = cx.add_window_view(|_, _| LongHost);
        cx.simulate_resize(size(px(393.), px(852.)));
        draw(cx);
        let trigger = cx.debug_bounds("long").unwrap();
        assert_eq!(trigger.left(), px(32.));
        assert!(trigger.right() <= px(361.), "phone {phone}: {trigger:?}");
    }
}
