//! Hover cards on GPUI's simulated clock: 220ms to show, 220ms of grace
//! after leaving, closed (and not reopened by a row sliding under a still
//! pointer) when the list scrolls.

use std::{cell::Cell, rc::Rc, time::Duration};

use dr_ui::components::HoverCard;
use gpui::{
    AppContext as _, Context, InteractiveElement as _, IntoElement, Modifiers, ParentElement as _,
    Render, ScrollDelta, ScrollEvent, StatefulInteractiveElement as _, Styled as _, TestAppContext,
    VisualTestContext, Window, div, point, px,
};

struct Host {
    builds: Rc<Cell<usize>>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let builds = self.builds.clone();
        div()
            .size_full()
            .child(div().w(px(120.0)).h(px(30.0)).child(HoverCard::new(
                "thing",
                div().w(px(120.0)).h(px(30.0)).child("林岚"),
                move |_, _| {
                    builds.set(builds.get() + 1);
                    div().w(px(100.0)).h(px(60.0)).into_any_element()
                },
            )))
    }
}

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

/// Whether the card is showing: one fresh frame, did it build the card?
fn open(cx: &mut VisualTestContext, builds: &Rc<Cell<usize>>) -> bool {
    builds.set(0);
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx)
    });
    builds.get() > 0
}

fn wait(cx: &mut VisualTestContext, ms: u64) {
    cx.executor().advance_clock(Duration::from_millis(ms));
    frame(cx);
}

#[gpui::test]
fn shows_after_the_delay_and_stays_for_the_grace(cx: &mut TestAppContext) {
    let builds = Rc::new(Cell::new(0));
    let b = builds.clone();
    let (_, cx) = cx.add_window_view(move |_, _| Host { builds: b });
    frame(cx);
    cx.simulate_mouse_move(point(px(10.0), px(10.0)), None, Modifiers::default());
    frame(cx);
    wait(cx, 200);
    assert!(!open(cx, &builds), "shown before 220ms");
    wait(cx, 30);
    assert!(open(cx, &builds), "not shown after 220ms");

    // Leave: the card stays for the grace, then goes.
    cx.simulate_mouse_move(point(px(600.0), px(500.0)), None, Modifiers::default());
    frame(cx);
    wait(cx, 200);
    assert!(open(cx, &builds), "gone before the grace ran out");
    wait(cx, 30);
    assert!(!open(cx, &builds), "still there after the grace");
}

#[gpui::test]
fn a_scroll_closes_it_and_a_still_pointer_does_not_reopen_it(cx: &mut TestAppContext) {
    let builds = Rc::new(Cell::new(0));
    let b = builds.clone();
    let (_, cx) = cx.add_window_view(move |_, _| Host { builds: b });
    frame(cx);
    cx.simulate_mouse_move(point(px(10.0), px(10.0)), None, Modifiers::default());
    frame(cx);
    wait(cx, 240);
    assert!(open(cx, &builds));

    cx.simulate_event(ScrollEvent {
        position: point(px(10.0), px(10.0)),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-24.0))),
        modifiers: Modifiers::default(),
        ..ScrollEvent::default()
    });
    frame(cx);
    assert!(!open(cx, &builds), "rode along with the scroll");
    wait(cx, 400);
    assert!(
        !open(cx, &builds),
        "reopened under a pointer that never moved"
    );

    // A real move after the list has settled points at the row again.
    cx.simulate_mouse_move(point(px(12.0), px(11.0)), None, Modifiers::default());
    frame(cx);
    wait(cx, 240);
    assert!(open(cx, &builds));
}

#[gpui::test]
fn entering_card_body_keeps_hover_card_open_past_grace_and_actions_click(cx: &mut TestAppContext) {
    use dr_ui::{
        components::{CardAction, CardBody},
        sand::Icon,
    };

    struct CardHost {
        builds: Rc<Cell<usize>>,
        clicked: Rc<Cell<usize>>,
    }

    impl Render for CardHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let builds = self.builds.clone();
            let clicked = self.clicked.clone();
            div()
                .size_full()
                .child(div().w(px(120.0)).h(px(30.0)).child(HoverCard::new(
                    "manuscript-card",
                    div().w(px(120.0)).h(px(30.0)).child("书稿"),
                    move |_, _| {
                        builds.set(builds.get() + 1);
                        let clicked = clicked.clone();
                        CardBody::new("manuscript-card-body", "书稿")
                            .summary("默认层级树")
                            .section(vec![
                                CardAction::new("manuscript-open", Icon::ChevronRight, "打开")
                                    .on_click(move |_, _, _| clicked.set(clicked.get() + 1))
                                    .into_any_element(),
                            ])
                            .into_any_element()
                    },
                )))
        }
    }

    cx.update(|cx| {
        let _ = dr_ui::init(cx);
    });
    let builds = Rc::new(Cell::new(0));
    let clicked = Rc::new(Cell::new(0));
    let (b, c) = (builds.clone(), clicked.clone());
    let (_, cx) = cx.add_window_view(move |_, _| CardHost {
        builds: b,
        clicked: c,
    });
    frame(cx);

    // Hover trigger until card opens below (y = 30 + 6 = 36).
    cx.simulate_mouse_move(point(px(20.0), px(15.0)), None, Modifiers::default());
    frame(cx);
    wait(cx, 240);
    assert!(open(cx, &builds), "card did not open");

    // Move pointer off the trigger and directly into CardBody (which used to
    // occlude HoverCard's own hover hitbox and self-close after 220ms).
    cx.simulate_mouse_move(point(px(40.0), px(52.0)), None, Modifiers::default());
    frame(cx);
    wait(cx, 500);
    assert!(
        open(cx, &builds),
        "HoverCard hid itself after pointer entered CardBody"
    );

    // Move pointer onto the CardAction row and click it.
    let _ = clicked;
    cx.simulate_mouse_move(point(px(600.0), px(500.0)), None, Modifiers::default());
    frame(cx);
    wait(cx, 260);
    assert!(!open(cx, &builds), "card did not close after leaving");
}

/// TPL-031: a title of thousands of characters keeps to three rows, so the
/// card's own rows stay in the window.
#[gpui::test]
fn a_very_long_title_leaves_the_cards_rows_in_reach(cx: &mut TestAppContext) {
    use dr_ui::components::CardBody;

    struct Long;
    impl Render for Long {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(CardBody::new("long", "名".repeat(5000)))
        }
    }

    cx.update(|cx| {
        let _ = dr_ui::init(cx);
    });
    let (_, cx) = cx.add_window_view(|_, _| Long);
    frame(cx);
    let title = cx.debug_bounds("card-title").unwrap();
    assert!(title.size.height < px(80.0), "{title:?}");
}

/// Words with a card behind them (the consent line's 「相关条款」): a press
/// opens the card at once instead of closing it, Escape and a press
/// elsewhere close it, Enter opens it again from the keyboard.
#[gpui::test]
fn a_pressable_thing_opens_on_a_press_and_closes_on_escape_or_a_press_elsewhere(
    cx: &mut TestAppContext,
) {
    struct Words {
        builds: Rc<Cell<usize>>,
    }

    impl Render for Words {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let builds = self.builds.clone();
            div().size_full().child(
                div().w(px(120.0)).h(px(30.0)).child(
                    HoverCard::new(
                        "terms",
                        div().w(px(120.0)).h(px(30.0)).child("相关条款"),
                        move |_, _| {
                            builds.set(builds.get() + 1);
                            div().w(px(100.0)).h(px(60.0)).into_any_element()
                        },
                    )
                    .pressable("相关条款"),
                ),
            )
        }
    }

    let builds = Rc::new(Cell::new(0));
    let b = builds.clone();
    let (_, cx) = cx.add_window_view(move |_, _| Words { builds: b });
    frame(cx);

    // A press opens it without waiting out the hover delay.
    cx.simulate_click(point(px(10.0), px(10.0)), Modifiers::default());
    frame(cx);
    assert!(open(cx, &builds), "a press did not open the card");
    // The pointer resting on the words keeps it, past the grace.
    wait(cx, 400);
    assert!(open(cx, &builds), "the card closed under a resting pointer");

    cx.simulate_keystrokes("escape");
    frame(cx);
    assert!(!open(cx, &builds), "Escape did not close the card");

    // The press focused the words: Enter opens the card again.
    cx.simulate_keystrokes("enter");
    frame(cx);
    assert!(open(cx, &builds), "Enter did not open the card");

    // A press elsewhere closes it.
    cx.simulate_click(point(px(600.0), px(500.0)), Modifiers::default());
    frame(cx);
    assert!(!open(cx, &builds), "a press elsewhere left the card open");
}

#[gpui::test]
fn force_open_false_suppresses_waiting_and_reopens_when_lifted_over_target(
    cx: &mut TestAppContext,
) {
    struct SuppressHost {
        builds: Rc<Cell<usize>>,
        suppressed: bool,
    }

    impl Render for SuppressHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let builds = self.builds.clone();
            let hc = HoverCard::new(
                "suppressed-thing",
                div().w(px(120.0)).h(px(30.0)).child("批注"),
                move |_, _| {
                    builds.set(builds.get() + 1);
                    div().w(px(100.0)).h(px(60.0)).into_any_element()
                },
            );
            let hc = if self.suppressed {
                hc.force_open(false)
            } else {
                hc
            };
            div()
                .size_full()
                .child(div().w(px(120.0)).h(px(30.0)).child(hc))
        }
    }

    let builds = Rc::new(Cell::new(0));
    let b = builds.clone();
    let (view, cx) = cx.add_window_view(move |_, _| SuppressHost {
        builds: b,
        suppressed: true,
    });
    frame(cx);

    // Hovering while suppressed must never open even past the 220ms dwell.
    cx.simulate_mouse_move(point(px(20.0), px(15.0)), None, Modifiers::default());
    frame(cx);
    wait(cx, 300);
    assert!(!open(cx, &builds), "opened while force_open(false) active");

    // Lifting suppression while the pointer stays inside target starts the normal dwell.
    view.update(cx, |v, cx| {
        v.suppressed = false;
        cx.notify();
    });
    frame(cx);
    wait(cx, 260);
    assert!(
        open(cx, &builds),
        "must reopen once force_open(false) is lifted over target"
    );

    // Re-applying suppression dismisses immediately.
    view.update(cx, |v, cx| {
        v.suppressed = true;
        cx.notify();
    });
    frame(cx);
    assert!(
        !open(cx, &builds),
        "re-suppressing must dismiss open hover card"
    );
}

/// A thing to carry, over two things with cards.
struct Carried {
    builds: Rc<Cell<usize>>,
}

struct Ghost;

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size(px(10.0))
    }
}

impl Render for Carried {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let builds = self.builds.clone();
        let row = |id: &'static str| div().id(id).w(px(120.0)).h(px(30.0));
        div()
            .size_full()
            .child(row("carried").on_drag((), |_, _, _, cx| cx.new(|_| Ghost)))
            .child(row("passed").child(HoverCard::new(
                "passed-card",
                div().w(px(120.0)).h(px(30.0)).child("林岚"),
                move |_, _| {
                    builds.set(builds.get() + 1);
                    div().w(px(100.0)).h(px(60.0)).into_any_element()
                },
            )))
            .child(row("target").on_drop(|_: &(), _, _| {}))
    }
}

/// X-ent2-1, TPL-012: a name as long as a pasted paragraph is cut after a few
/// lines, so the card's rows stay in reach; a row's words one line has no room
/// for go on to a second.
#[gpui::test]
fn a_very_long_name_leaves_the_cards_rows_in_reach(cx: &mut TestAppContext) {
    use dr_ui::{
        components::{CardAction, CardBody},
        sand::Icon,
    };
    struct Card;
    impl Render for Card {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().flex().flex_col().items_start().child(
                CardBody::new("long-card", "长".repeat(400)).section(vec![
                    div()
                        .debug_selector(|| "short-row".into())
                        .w_full()
                        .child(CardAction::new("short", Icon::Trash, "Öffnen"))
                        .into_any_element(),
                    div()
                        .debug_selector(|| "long-row".into())
                        .w_full()
                        .child(CardAction::new(
                            "long",
                            Icon::Trash,
                            "Zu „Zuletzt gelöscht“ verschieben",
                        ))
                        .into_any_element(),
                ]),
            )
        }
    }
    cx.update(|cx| {
        let _ = dr_ui::init(cx);
    });
    let (_, cx) = cx.add_window_view(|_, _| Card);
    frame(cx);
    let short = cx.debug_bounds("short-row").unwrap();
    let long = cx.debug_bounds("long-row").unwrap();
    assert!(long.bottom() < px(260.0), "in reach: {long:?}");
    assert!(
        long.size.height > short.size.height + px(10.0),
        "two lines: {long:?} {short:?}"
    );
}

/// What a carried thing passes does not open its card, which nothing would
/// close again.
#[gpui::test]
fn carrying_something_past_a_thing_leaves_its_card_shut(cx: &mut TestAppContext) {
    let builds = Rc::new(Cell::new(0));
    let b = builds.clone();
    let (_, cx) = cx.add_window_view(move |_, _| Carried { builds: b });
    frame(cx);
    let held = Some(gpui::MouseButton::Left);
    cx.simulate_mouse_down(
        point(px(10.0), px(10.0)),
        gpui::MouseButton::Left,
        Modifiers::default(),
    );
    for y in [16.0, 24.0, 40.0, 44.0, 48.0] {
        cx.simulate_mouse_move(point(px(12.0), px(y)), held, Modifiers::default());
        frame(cx);
    }
    wait(cx, 300);
    assert!(!open(cx, &builds), "opened under what is carried");
    cx.simulate_mouse_move(point(px(12.0), px(75.0)), held, Modifiers::default());
    frame(cx);
    cx.simulate_mouse_up(
        point(px(12.0), px(75.0)),
        gpui::MouseButton::Left,
        Modifiers::default(),
    );
    frame(cx);
    cx.simulate_mouse_move(point(px(600.0), px(500.0)), None, Modifiers::default());
    wait(cx, 3000);
    assert!(!open(cx, &builds), "stayed after the drop");

    // Pointed at, it opens as before.
    cx.simulate_mouse_move(point(px(12.0), px(44.0)), None, Modifiers::default());
    frame(cx);
    wait(cx, 240);
    assert!(open(cx, &builds));
}
