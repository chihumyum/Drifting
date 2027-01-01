//! The multi-line input under GPUI's test platform, whose stand-in font
//! gives every character the same advance (0.6 em: 6px at 10px), so rows
//! break at known places: it wraps to its width and grows a row at a time,
//! Up and Down keep their aim, Enter makes a paragraph or submits a title,
//! and losing focus discards the composition.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use dr_ui::input::{FieldEvent, TextArea, set_discard_marked_text};
use gpui::{
    AppContext as _, Context, Entity, EntityInputHandler, Focusable as _, InteractiveElement as _,
    IntoElement, MouseButton, MouseDownEvent, ParentElement as _, PlatformInput, Render,
    Styled as _, TestAppContext, VisualTestContext, Window, div, point, px,
};

/// Ten characters to a row.
const WIDTH: f32 = 60.0;
const ROW: f32 = 20.0;

struct Host {
    area: Entity<TextArea>,
    events: Rc<RefCell<Vec<FieldEvent>>>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            div()
                .debug_selector(|| "area".into())
                .w(px(WIDTH))
                .text_size(px(10.0))
                .line_height(px(ROW))
                .child(self.area.clone()),
        )
    }
}

type Events = Rc<RefCell<Vec<FieldEvent>>>;

fn host(
    cx: &mut TestAppContext,
    make: impl FnOnce(TextArea) -> TextArea + 'static,
) -> (Entity<TextArea>, Events, &mut VisualTestContext) {
    cx.update(|cx| cx.bind_keys(dr_ui::input::bindings()));
    let (host, cx) = cx.add_window_view(|window, cx| {
        let area = cx.new(|cx| make(TextArea::new("area", window, cx)));
        let events = Rc::new(RefCell::new(Vec::new()));
        let sink = events.clone();
        cx.subscribe(&area, move |_, _, event: &FieldEvent, _| {
            sink.borrow_mut().push(event.clone());
        })
        .detach();
        Host { area, events }
    });
    let (area, events) = host.read_with(cx, |h, _| (h.area.clone(), h.events.clone()));
    cx.update(|window, cx| {
        window.activate_window();
        window.focus(&area.focus_handle(cx), cx);
    });
    cx.run_until_parked();
    (area, events, cx)
}

fn height(cx: &mut VisualTestContext) -> f32 {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    f32::from(cx.debug_bounds("area").expect("drawn").size.height)
}

fn type_in(area: &Entity<TextArea>, text: &str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        area.update(cx, |a, cx| a.replace_text_in_range(None, text, window, cx))
    });
}

fn caret(area: &Entity<TextArea>, cx: &mut VisualTestContext) -> usize {
    area.read_with(cx, |a, _| a.composer().cursor())
}

/// Byte offset of character `n` in a run of CJK characters.
fn ch(n: usize) -> usize {
    n * 3
}

#[gpui::test]
fn it_wraps_to_its_width_and_grows_a_row_at_a_time(cx: &mut TestAppContext) {
    let (area, _, cx) = host(cx, |a| a.placeholder("梗概"));
    assert_eq!(height(cx), ROW, "empty, one row (the placeholder's)");
    type_in(&area, "一二三四五六七八九十甲乙", cx);
    assert_eq!(height(cx), 2.0 * ROW);
    assert_eq!(area.read_with(cx, |a, _| a.rows()), 2);
    type_in(&area, "丙丁戊己庚辛壬癸子丑", cx);
    assert_eq!(height(cx), 3.0 * ROW);
    // A paragraph of its own starts a row.
    cx.simulate_keystrokes("enter");
    type_in(&area, "寅", cx);
    assert_eq!(height(cx), 4.0 * ROW);
    assert_eq!(
        area.read_with(cx, |a, _| a.text()),
        "一二三四五六七八九十甲乙丙丁戊己庚辛壬癸子丑\n寅"
    );
}

/// iOS's keyboard sends Return as the text "\n" (`gpui_ime::keys`): it is
/// Enter, a paragraph in a note and the confirmation of a title.
#[gpui::test]
fn return_that_arrives_as_text_is_enter(cx: &mut TestAppContext) {
    let (area, events, cx) = host(cx, |a| a.with_text("甲乙"));
    gpui_ime::keys::set_arrive_as_text(true);
    type_in(&area, "\n", cx);
    cx.run_until_parked();
    type_in(&area, "丙", cx);
    assert_eq!(area.read_with(cx, |a, _| a.text()), "甲乙\n丙");
    assert!(
        !events
            .borrow()
            .iter()
            .any(|e| matches!(e, FieldEvent::Submitted(_)))
    );
    let (title, events, cx) = host(cx, |a| a.with_text("春晓").submit_on_enter());
    type_in(&title, "\n", cx);
    cx.run_until_parked();
    gpui_ime::keys::set_arrive_as_text(cfg!(target_os = "ios"));
    assert_eq!(title.read_with(cx, |a, _| a.text()), "春晓");
    assert!(
        events
            .borrow()
            .iter()
            .any(|e| matches!(e, FieldEvent::Submitted(text) if text == "春晓"))
    );
}

/// iOS's keyboard remembers what it typed (`gpui_ime::told`): it hears of
/// the changes it did not make, once each.
#[gpui::test]
fn the_keyboard_hears_of_what_it_did_not_type(cx: &mut TestAppContext) {
    let (area, _, cx) = host(cx, |a| a.with_text("甲"));
    gpui_ime::keys::set_arrive_as_text(true);
    height(cx);
    let news = |cx: &mut VisualTestContext| {
        height(cx);
        area.read_with(cx, |a, _| a.keyboard_news())
    };
    type_in(&area, "乙", cx);
    cx.update(|window, cx| {
        area.update(cx, |a, cx| {
            a.replace_and_mark_text_in_range(None, "bing", Some(4..4), window, cx)
        })
    });
    height(cx);
    type_in(&area, "丙", cx);
    assert_eq!(news(cx), 0, "typed and composed");
    // A message box after sending.
    area.update(cx, |a, cx| a.set_text("", cx));
    assert_eq!(news(cx), 1, "emptied");
    assert_eq!(news(cx), 1);
    // Return is a key of the app's.
    type_in(&area, "\n", cx);
    cx.run_until_parked();
    let told = news(cx);
    gpui_ime::keys::set_arrive_as_text(cfg!(target_os = "ios"));
    assert_eq!(told, 2);
}

#[gpui::test]
fn punctuation_wrap_is_opt_in_and_the_caret_follows_its_rows(cx: &mut TestAppContext) {
    for wrap in [false, true] {
        let (area, _, cx) = host(cx, move |a| if wrap { a.wrap_punctuation() } else { a });
        let text = "一二三四五六七八九十！”";
        type_in(&area, text, cx);
        assert_eq!(height(cx), ROW * if wrap { 2.0 } else { 1.0 });
        assert_eq!(
            area.read_with(cx, |a, _| a.rows()),
            if wrap { 2 } else { 1 }
        );
        if wrap {
            cx.simulate_keystrokes("home");
            assert_eq!(caret(&area, cx), ch(9), "十 and both marks moved together");
            cx.simulate_keystrokes("up end");
            assert_eq!(
                caret(&area, cx),
                ch(9),
                "the first row ends at the same boundary"
            );
            cx.simulate_keystrokes("down end");
            assert_eq!(caret(&area, cx), text.len());
        }
        assert_eq!(area.read_with(cx, |a, _| a.text()), text);
    }
}

#[gpui::test]
fn up_and_down_keep_their_aim(cx: &mut TestAppContext) {
    let (area, _, cx) = host(cx, |a| {
        a.with_text("一二三四五六七八九十甲乙丙丁戊己庚辛壬癸子丑寅")
    });
    height(cx);
    // On the eighth character of the first row; down lands under it.
    cx.update(|window, cx| area.update(cx, |a, cx| a.set_selected_text_range(8..8, window, cx)));
    cx.simulate_keystrokes("down");
    assert_eq!(caret(&area, cx), ch(18));
    // The last row is three long: the caret stops at its end …
    cx.simulate_keystrokes("down");
    assert_eq!(caret(&area, cx), ch(23));
    // … and coming back up it finds the same column again.
    cx.simulate_keystrokes("up up");
    assert_eq!(caret(&area, cx), ch(8));
    // Past the first row is the start; past the last, the end.
    cx.simulate_keystrokes("up");
    assert_eq!(caret(&area, cx), 0);
    cx.simulate_keystrokes("down down down");
    assert_eq!(caret(&area, cx), ch(23));
    // Shift selects down a row.
    cx.update(|window, cx| area.update(cx, |a, cx| a.set_selected_text_range(2..2, window, cx)));
    cx.simulate_keystrokes("shift-down");
    assert_eq!(
        area.read_with(cx, |a, _| a.composer().selection()),
        ch(2)..ch(12)
    );
}

#[gpui::test]
fn home_and_end_stay_on_the_row(cx: &mut TestAppContext) {
    let (area, _, cx) = host(cx, |a| a.with_text("一二三四五六七八九十甲乙丙"));
    height(cx);
    cx.update(|window, cx| area.update(cx, |a, cx| a.set_selected_text_range(3..3, window, cx)));
    // The end of the first row is where the second begins; the caret stays
    // on the first, and what is typed there goes before 甲.
    cx.simulate_keystrokes("end");
    assert_eq!(caret(&area, cx), ch(10));
    cx.simulate_keystrokes("up");
    assert_eq!(caret(&area, cx), 0, "it was on the first row");
    cx.simulate_keystrokes("down home");
    assert_eq!(caret(&area, cx), ch(10), "home of the second row");
    type_in(&area, "〇", cx);
    assert_eq!(
        area.read_with(cx, |a, _| a.text()),
        "一二三四五六七八九十〇甲乙丙"
    );
}

#[gpui::test]
fn enter_makes_a_paragraph(cx: &mut TestAppContext) {
    let (area, events, cx) = host(cx, |a| a.with_text("雾港"));
    cx.simulate_keystrokes("enter");
    assert_eq!(area.read_with(cx, |a, _| a.text()), "雾港\n");
    let submit = if cfg!(target_os = "macos") {
        "cmd-enter"
    } else {
        "ctrl-enter"
    };
    cx.simulate_keystrokes(submit);
    cx.simulate_keystrokes("escape");
    assert_eq!(
        *events.borrow(),
        vec![
            FieldEvent::Changed("雾港\n".into()),
            FieldEvent::Submitted("雾港\n".into()),
            FieldEvent::Cancelled,
        ]
    );
}

#[gpui::test]
fn a_title_submits_on_enter_and_never_breaks(cx: &mut TestAppContext) {
    let (area, events, cx) = host(cx, |a| a.with_text("第三章\n雾港").submit_on_enter());
    assert_eq!(area.read_with(cx, |a, _| a.text()), "第三章 雾港");
    cx.simulate_keystrokes("enter");
    assert_eq!(area.read_with(cx, |a, _| a.text()), "第三章 雾港");
    type_in(&area, "\r\n灯塔", cx);
    assert_eq!(area.read_with(cx, |a, _| a.text()), "第三章 雾港 灯塔");
    // Enter while composing chooses the candidate.
    cx.update(|window, cx| {
        area.update(cx, |a, cx| {
            a.replace_and_mark_text_in_range(None, "deng", Some(4..4), window, cx)
        })
    });
    cx.simulate_keystrokes("enter");
    assert_eq!(
        *events.borrow(),
        vec![
            FieldEvent::Submitted("第三章 雾港".into()),
            FieldEvent::Changed("第三章 雾港 灯塔".into()),
        ]
    );
}

#[gpui::test]
fn losing_focus_discards_the_composition(cx: &mut TestAppContext) {
    let discards = Rc::new(Cell::new(0));
    let count = discards.clone();
    cx.update(|cx| set_discard_marked_text(cx, move |_| count.set(count.get() + 1)));
    let (area, events, cx) = host(cx, |a| a.with_text("林"));
    cx.update(|window, cx| {
        area.update(cx, |a, cx| {
            a.replace_and_mark_text_in_range(None, "lan", Some(3..3), window, cx)
        })
    });
    assert!(area.read_with(cx, |a, _| a.is_composing()));
    cx.update(|window, cx| window.blur(cx));
    cx.run_until_parked();
    assert_eq!(area.read_with(cx, |a, _| a.text()), "林");
    assert!(!area.read_with(cx, |a, _| a.is_composing()));
    assert_eq!(discards.get(), 1);
    // The input method's late word is not taken.
    type_in(&area, "岚", cx);
    assert_eq!(area.read_with(cx, |a, _| a.text()), "林");
    assert_eq!(*events.borrow(), vec![FieldEvent::Blurred]);
}

/// On macOS GPUI ends a composition as a mouse button goes down and asks
/// the field to unmark it, before the press reaches the field.
#[gpui::test]
fn a_press_drops_the_composition_and_places_the_caret(cx: &mut TestAppContext) {
    let pressing = Rc::new(Cell::new(false));
    let press = pressing.clone();
    cx.update(|cx| {
        set_discard_marked_text(cx, |_| {});
        dr_ui::input::set_pointer_press_in_flight(cx, move || press.get());
    });
    // Ten characters to a row: 「一二三lan四五六七」, then 「八九」.
    let text = "一二三四五六七八九";
    let (area, events, cx) = host(cx, move |a| a.with_text(text));
    let compose = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            area.update(cx, |a, cx| {
                a.set_text(text, cx);
                a.set_selected_text_range(3..3, window, cx);
                a.replace_and_mark_text_in_range(None, "lan", Some(3..3), window, cx);
            })
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    };
    compose(cx);
    let origin = cx.debug_bounds("area").expect("drawn").origin;
    // Column and row on screen, and the caret in the text without the pinyin.
    for (column, row, caret) in [(1, 0, 1), (4, 0, 3), (8, 0, 5), (0, 1, 7), (5, 1, 9)] {
        let position = origin + point(px(column as f32 * 6.0 + 1.0), px(ROW * row as f32 + 5.0));
        pressing.set(true);
        cx.update(|window, cx| {
            area.update(cx, |a, cx| a.unmark_text(window, cx));
            let press = MouseDownEvent {
                button: MouseButton::Left,
                position,
                click_count: 1,
                ..Default::default()
            };
            window.dispatch_event(PlatformInput::MouseDown(press), cx);
        });
        pressing.set(false);
        assert_eq!(area.read_with(cx, |a, _| a.text()), text);
        assert!(!area.read_with(cx, |a, _| a.is_composing()));
        assert_eq!(
            area.read_with(cx, |a, _| a.composer().selection()),
            ch(caret)..ch(caret),
            "pressed at column {column} of row {row}"
        );
        compose(cx);
    }
    assert!(events.borrow().is_empty(), "{:?}", events.borrow());

    // Without a press the input method means its text to stay.
    cx.update(|window, cx| area.update(cx, |a, cx| a.unmark_text(window, cx)));
    assert_eq!(area.read_with(cx, |a, _| a.text()), "一二三lan四五六七八九");
}

#[gpui::test]
fn a_framed_area_is_a_slip_a_few_rows_high_that_grows(cx: &mut TestAppContext) {
    let (area, _, cx) = host(cx, |a| a.framed(3.0));
    let line = cx.update(|window, cx| dr_ui::Theme::of(window, cx).scale.line_body);
    // 8px above and below, three rows of the interface's body type.
    let empty = height(cx);
    assert_eq!(empty, 16.0 + 3.0 * line);
    // More than three rows of text: it grows with them.
    type_in(&area, &"字".repeat(200), cx);
    let full = height(cx);
    assert!(full > empty, "{full} after {empty}");
    let rows = area.read_with(cx, |a, _| a.rows()) as f32;
    assert_eq!(full, 16.0 + rows * line);
    // A press on the slip's padding puts the caret in it.
    cx.update(|window, cx| window.blur(cx));
    let origin = cx.debug_bounds("area").unwrap().origin;
    cx.simulate_click(
        origin + gpui::point(px(4.0), px(3.0)),
        gpui::Modifiers::none(),
    );
    assert!(cx.update(|window, cx| area.focus_handle(cx).is_focused(window)));
}

/// As the one-line field: on a phone, the words chosen in an area nobody
/// writes in any more have no mark (X-r5and-1: a new entry's title, whose
/// words are chosen for it, went on looking marked from the prose).
#[gpui::test]
fn a_phones_area_shows_no_selection_while_nobody_writes_in_it(cx: &mut TestAppContext) {
    let (area, _, cx) = host(cx, |a| a.with_text("新条目"));
    let mut marks = |phone: bool, written: bool, selected: bool| {
        cx.update(|window, cx| {
            cx.set_global(dr_ui::ThemeSettings {
                phone,
                ..Default::default()
            });
            if written {
                window.focus(&area.focus_handle(cx), cx);
            } else {
                window.blur(cx);
            }
            area.update(cx, |a, cx| {
                a.set_text("新条目", cx);
                if selected {
                    a.select_all_text(cx);
                }
            });
            window.refresh();
        });
        cx.run_until_parked();
        cx.update(|window, _| window.painted_quads().len())
    };
    assert_eq!(marks(false, false, true), marks(false, false, false) + 1);
    assert_eq!(marks(true, false, true), marks(true, false, false));
    // Written in, it has its selection; without one, its caret.
    assert_eq!(marks(true, true, true), marks(true, false, false) + 1);
}

#[gpui::test]
fn empty_unranged_input_cancels_only_marked_text(cx: &mut TestAppContext) {
    let (input, events, cx) = host(cx, |a| a.with_text("林"));
    cx.update(|window, cx| {
        input.update(cx, |f, cx| {
            f.select_all_text(cx);
            f.replace_text_in_range(None, "", window, cx);
            assert_eq!(f.text(), "林");
            assert_eq!(f.composer().selected_utf16(), 0..1);
            f.set_selected_text_range(1..1, window, cx);
            f.replace_and_mark_text_in_range(None, "lan", Some(3..3), window, cx);
            f.replace_text_in_range(None, "", window, cx);
            assert!(!f.is_composing());
            assert_eq!(f.text(), "林");
            assert_eq!(f.composer().selected_utf16(), 1..1);
        })
    });
    assert!(events.borrow().is_empty());
    // Named deletions still mean deletion, as do the normal editing keys.
    cx.update(|window, cx| {
        input.update(cx, |f, cx| {
            f.replace_text_in_range(Some(0..1), "", window, cx);
            assert_eq!(f.text(), "");
        })
    });
    assert_eq!(
        events.borrow().as_slice(),
        &[FieldEvent::Changed(String::new())]
    );
}

#[gpui::test]
fn native_focus_loss_rejects_each_ime_entry_before_gpui_blur(cx: &mut TestAppContext) {
    let away = Rc::new(Cell::new(false));
    let native_focus = away.clone();
    let discards = Rc::new(Cell::new(0));
    let count = discards.clone();
    cx.update(|cx| {
        dr_ui::input::set_window_has_keyboard(cx, move |_| !native_focus.get());
        dr_ui::input::set_discard_marked_text(cx, move |_| count.set(count.get() + 1));
    });
    let (input, events, cx) = host(cx, |a| a.with_text("林"));
    for entry in 0..3 {
        cx.update(|window, cx| {
            input.update(cx, |f, cx| {
                f.replace_and_mark_text_in_range(None, "lan", Some(3..3), window, cx);
                assert!(f.is_composing());
                // The native keyboard has left; GPUI still remembers this field.
                away.set(true);
                assert!(f.focus_handle(cx).is_focused(window));
                match entry {
                    0 => f.replace_text_in_range(None, "lan", window, cx),
                    1 => f.replace_and_mark_text_in_range(None, "la", None, window, cx),
                    _ => f.unmark_text(window, cx),
                }
                assert!(!f.is_composing());
                assert_eq!(f.text(), "林");
                f.replace_text_in_range(None, "late", window, cx);
                f.replace_and_mark_text_in_range(None, "late", None, window, cx);
                f.unmark_text(window, cx);
                assert!(!f.is_composing());
                assert_eq!(f.text(), "林");
            })
        });
        assert_eq!(discards.get(), entry + 1);
        assert!(events.borrow().is_empty());
        away.set(false);
    }
    // The delayed blur does not cancel twice.
    cx.update(|window, cx| window.blur(cx));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
    assert_eq!(discards.get(), 3);
    cx.update(|window, cx| window.focus(&input.focus_handle(cx), cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        input.update(cx, |f, cx| {
            f.replace_and_mark_text_in_range(None, "lan", None, window, cx);
            f.replace_text_in_range(None, "岚", window, cx);
            assert_eq!(f.text(), "林岚");
        })
    });
    assert_eq!(
        events.borrow().last(),
        Some(&FieldEvent::Changed("林岚".into()))
    );
}
