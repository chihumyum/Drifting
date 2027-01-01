//! The single-line input under GPUI's test platform: the owner never hears
//! about half-composed text, Enter while composing is the input method's,
//! and losing focus (or the window) discards the composition here and in the
//! system input method.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use dr_ui::{
    input::{FieldEvent, TextArea, TextField, tab_through},
    theme::ThemeSettings,
};
use gpui::{
    AppContext as _, Context, Entity, EntityInputHandler, Focusable as _, InteractiveElement as _,
    IntoElement, MouseButton, MouseDownEvent, ParentElement as _, PlatformInput, Render,
    Styled as _, TestAppContext, Window, div, point, px,
};

struct Host {
    field: Entity<TextField>,
    events: Rc<RefCell<Vec<FieldEvent>>>,
}

impl Host {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Host {
        let field = cx.new(|cx| TextField::new("title", window, cx).with_text("林"));
        let events = Rc::new(RefCell::new(Vec::new()));
        let sink = events.clone();
        cx.subscribe(&field, move |_, _, event: &FieldEvent, _| {
            sink.borrow_mut().push(event.clone());
        })
        .detach();
        Host { field, events }
    }
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.field.clone())
    }
}

/// iOS's keyboard sends Return as the text "\n" (`gpui_ime::keys`): in a
/// single line it submits, and is no space at the end.
#[gpui::test]
fn return_that_arrives_as_text_submits(cx: &mut TestAppContext) {
    cx.update(|cx| cx.bind_keys(dr_ui::input::field::bindings()));
    let (host, cx) = cx.add_window_view(Host::new);
    let (field, events) = host.read_with(cx, |h, _| (h.field.clone(), h.events.clone()));
    cx.update(|window, cx| {
        window.activate_window();
        window.focus(&field.focus_handle(cx), cx);
    });
    cx.run_until_parked();
    let insert = |text: &str, cx: &mut gpui::VisualTestContext| {
        cx.update(|window, cx| {
            field.update(cx, |f, cx| f.replace_text_in_range(None, text, window, cx))
        });
        cx.run_until_parked();
    };
    gpui_ime::keys::set_arrive_as_text(true);
    insert("\n", cx);
    gpui_ime::keys::set_arrive_as_text(cfg!(target_os = "ios"));
    assert_eq!(field.read_with(cx, |f, _| f.text()), "林");
    let submitted = |events: &[FieldEvent]| {
        events
            .iter()
            .filter(|e| matches!(e, FieldEvent::Submitted(text) if text == "林"))
            .count()
    };
    assert_eq!(submitted(&events.borrow()), 1);
}

#[gpui::test]
fn secure_field_masks_paint_and_ime_and_never_copies_the_secret(cx: &mut TestAppContext) {
    cx.update(|cx| cx.bind_keys(dr_ui::input::field::bindings()));
    let (host, cx) = cx.add_window_view(|window, cx| {
        let mut host = Host::new(window, cx);
        host.field = cx.new(|cx| {
            TextField::new("credential", window, cx)
                .secure(true)
                .with_text("synthetic-密🔑")
        });
        host
    });
    let field = host.read_with(cx, |host, _| host.field.clone());
    cx.update(|window, cx| {
        window.focus(&field.focus_handle(cx), cx);
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("unchanged".into()));
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let length = "synthetic-密🔑".encode_utf16().count();
    assert_eq!(
        field.read_with(cx, |field, _| field.display_text()),
        "•".repeat(length)
    );
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            let mut actual = None;
            assert_eq!(
                field.text_for_range(0..length, &mut actual, window, cx),
                Some("•".repeat(length))
            );
            assert_eq!(actual, Some(0..length));
            field.select_all_text(cx);
        })
    });
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-c cmd-x"
    } else {
        "ctrl-c ctrl-x"
    });
    assert_eq!(
        field.read_with(cx, |field, _| field.text()),
        "synthetic-密🔑"
    );
    assert_eq!(
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text())),
        Some("unchanged".into())
    );
    assert!(
        !format!("{:?}", FieldEvent::Submitted("synthetic-secret".into()))
            .contains("synthetic-secret")
    );
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.replace_and_mark_text_in_range(None, "秘密", Some(2..2), window, cx);
            let mut actual = None;
            assert_eq!(
                field.text_for_range(0..2, &mut actual, window, cx),
                Some("••".into())
            );
        })
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

#[gpui::test]
fn composition_is_shown_but_never_reported(cx: &mut TestAppContext) {
    cx.update(|cx| cx.bind_keys(dr_ui::input::field::bindings()));
    let (host, cx) = cx.add_window_view(Host::new);
    let (field, events) = host.read_with(cx, |h, _| (h.field.clone(), h.events.clone()));
    cx.update(|window, cx| window.focus(&field.focus_handle(cx), cx));
    cx.run_until_parked();

    cx.update(|window, cx| {
        field.update(cx, |f, cx| {
            f.replace_and_mark_text_in_range(None, "l", Some(1..1), window, cx);
            f.replace_and_mark_text_in_range(None, "lan", Some(3..3), window, cx);
        })
    });
    assert!(events.borrow().is_empty(), "{:?}", events.borrow());
    assert_eq!(field.read_with(cx, |f, _| f.text()), "林");
    assert!(field.read_with(cx, |f, _| f.is_composing()));

    // Enter chooses the candidate; it does not submit the field.
    cx.simulate_keystrokes("enter");
    assert!(events.borrow().is_empty(), "{:?}", events.borrow());

    cx.update(|window, cx| {
        field.update(cx, |f, cx| f.replace_text_in_range(None, "岚", window, cx))
    });
    assert_eq!(
        events.borrow().as_slice(),
        &[FieldEvent::Changed("林岚".into())]
    );
    cx.simulate_keystrokes("enter");
    assert_eq!(
        events.borrow().last(),
        Some(&FieldEvent::Submitted("林岚".into()))
    );
}

/// Counts the field's calls to the system input method.
fn count_discards(cx: &mut TestAppContext) -> Rc<Cell<usize>> {
    let calls = Rc::new(Cell::new(0));
    let seen = calls.clone();
    cx.update(|cx| dr_ui::input::set_discard_marked_text(cx, move |_| seen.set(seen.get() + 1)));
    calls
}

#[gpui::test]
fn losing_focus_discards_the_composition(cx: &mut TestAppContext) {
    let discards = count_discards(cx);
    let (host, cx) = cx.add_window_view(Host::new);
    let (field, events) = host.read_with(cx, |h, _| (h.field.clone(), h.events.clone()));
    // Focus listeners run when a frame sees the focus change.
    let frame = |cx: &mut gpui::VisualTestContext| {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    };
    cx.update(|window, _| window.activate_window());
    cx.update(|window, cx| window.focus(&field.focus_handle(cx), cx));
    frame(cx);
    // Leaving with nothing marked asks the system for nothing.
    cx.update(|window, cx| window.blur(cx));
    frame(cx);
    assert_eq!(discards.get(), 0);
    cx.update(|window, cx| window.focus(&field.focus_handle(cx), cx));
    frame(cx);
    cx.update(|window, cx| {
        field.update(cx, |f, cx| {
            f.replace_and_mark_text_in_range(None, "wu gang", Some(7..7), window, cx)
        })
    });
    cx.update(|window, cx| window.blur(cx));
    frame(cx);
    assert!(!field.read_with(cx, |f, _| f.is_composing()));
    assert_eq!(field.read_with(cx, |f, _| f.text()), "林");
    assert_eq!(
        field.read_with(cx, |f, _| f.composer().text().to_string()),
        "林"
    );
    assert_eq!(discards.get(), 1, "the system input method is told once");
    // The window still routes the input method here until the next frame;
    // a late commit of the pinyin is not taken.
    cx.update(|window, cx| {
        field.update(cx, |f, cx| {
            f.replace_text_in_range(None, "wu gang", window, cx)
        })
    });
    assert_eq!(field.read_with(cx, |f, _| f.text()), "林");
    let seen = events.borrow();
    assert!(
        !seen.iter().any(|e| matches!(e, FieldEvent::Changed(_))),
        "{seen:?}"
    );
    assert_eq!(
        seen.iter().filter(|e| **e == FieldEvent::Blurred).count(),
        2
    );
}

#[gpui::test]
fn switching_apps_discards_the_composition(cx: &mut TestAppContext) {
    let discards = count_discards(cx);
    let (host, cx) = cx.add_window_view(Host::new);
    let (field, events) = host.read_with(cx, |h, _| (h.field.clone(), h.events.clone()));
    cx.update(|window, _| window.activate_window());
    cx.update(|window, cx| window.focus(&field.focus_handle(cx), cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        field.update(cx, |f, cx| {
            f.replace_and_mark_text_in_range(None, "deng", None, window, cx)
        })
    });
    cx.deactivate_window();
    cx.run_until_parked();
    assert!(!field.read_with(cx, |f, _| f.is_composing()));
    assert_eq!(field.read_with(cx, |f, _| f.text()), "林");
    assert_eq!(discards.get(), 1, "once, though the window also blurs it");
    let seen = events.borrow();
    assert!(
        !seen.iter().any(|e| matches!(e, FieldEvent::Changed(_))),
        "{seen:?}"
    );
}

/// On macOS GPUI ends a composition as a mouse button goes down and asks
/// the field to unmark it, before the press reaches the field.
#[gpui::test]
fn a_press_drops_the_composition_and_places_the_caret(cx: &mut TestAppContext) {
    count_discards(cx);
    let pressing = Rc::new(Cell::new(false));
    let press = pressing.clone();
    cx.update(|cx| dr_ui::input::set_pointer_press_in_flight(cx, move || press.get()));
    let (host, cx) = cx.add_window_view(Host::new);
    let (field, events) = host.read_with(cx, |h, _| (h.field.clone(), h.events.clone()));
    cx.update(|window, cx| {
        window.activate_window();
        window.focus(&field.focus_handle(cx), cx);
    });
    let compose = |cx: &mut gpui::VisualTestContext| {
        cx.update(|window, cx| {
            field.update(cx, |f, cx| {
                f.set_text("林中", cx);
                f.set_selected_text_range(0..0, window, cx);
                f.replace_and_mark_text_in_range(None, "lan", Some(3..3), window, cx);
            })
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    };
    // 「lan林中」 is on screen.
    compose(cx);
    let at = |index: usize, cx: &mut gpui::VisualTestContext| {
        cx.update(|window, cx| {
            field.update(cx, |f, cx| {
                (0..400)
                    .map(|x| point(px(x as f32), px(12.0)))
                    .find(|at| f.character_index_for_point(*at, window, cx) == Some(index))
                    .expect("the character is on screen")
            })
        })
    };
    // Between 林 and 中, inside the pinyin, and past the end.
    for (on_screen, caret) in [(4, "林".len()), (1, 0), (5, "林中".len())] {
        let position = at(on_screen, cx);
        pressing.set(true);
        cx.update(|window, cx| {
            field.update(cx, |f, cx| f.unmark_text(window, cx));
            let press = MouseDownEvent {
                button: MouseButton::Left,
                position,
                click_count: 1,
                ..Default::default()
            };
            window.dispatch_event(PlatformInput::MouseDown(press), cx);
        });
        pressing.set(false);
        assert_eq!(field.read_with(cx, |f, _| f.text()), "林中");
        assert!(!field.read_with(cx, |f, _| f.is_composing()));
        assert_eq!(
            field.read_with(cx, |f, _| f.composer().selection()),
            caret..caret,
            "pressed on character {on_screen}"
        );
        compose(cx);
    }
    assert!(events.borrow().is_empty(), "{:?}", events.borrow());

    // Without a press the input method means its text to stay.
    cx.update(|window, cx| field.update(cx, |f, cx| f.unmark_text(window, cx)));
    assert_eq!(field.read_with(cx, |f, _| f.text()), "lan林中");
}

/// A bare field and a framed one, in a 34px title's type.
struct Titles {
    bare: Entity<TextField>,
    framed: Entity<TextField>,
}

impl Render for Titles {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .text_size(gpui::px(34.0))
            .line_height(gpui::px(44.0))
            .child(
                div()
                    .debug_selector(|| "bare".into())
                    .child(self.bare.clone()),
            )
            .child(
                div()
                    .debug_selector(|| "framed".into())
                    .child(self.framed.clone()),
            )
    }
}

#[gpui::test]
fn a_bare_field_takes_the_type_around_it(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|window, cx| Titles {
        bare: cx.new(|cx| {
            TextField::new("bare", window, cx)
                .bare()
                .with_text("雾港纪事")
        }),
        framed: cx.new(|cx| TextField::new("framed", window, cx).with_text("雾港纪事")),
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let bare = cx.debug_bounds("bare").expect("drawn");
    let framed = cx.debug_bounds("framed").expect("drawn");
    // The title's own row, no frame or padding; the framed one keeps the
    // control's height and the interface's size.
    assert_eq!(f32::from(bare.size.height), 44.0);
    assert!(f32::from(framed.size.height) < 44.0, "{framed:?}");
}

#[gpui::test]
fn empty_unranged_input_cancels_only_marked_text(cx: &mut TestAppContext) {
    let (host, cx) = cx.add_window_view(Host::new);
    let (input, events) = host.read_with(cx, |h, _| (h.field.clone(), h.events.clone()));
    cx.update(|window, cx| {
        window.activate_window();
        window.focus(&input.focus_handle(cx), cx);
    });
    cx.run_until_parked();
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
    let (host, cx) = cx.add_window_view(Host::new);
    let (input, events) = host.read_with(cx, |h, _| (h.field.clone(), h.events.clone()));
    cx.update(|window, cx| {
        window.activate_window();
        window.focus(&input.focus_handle(cx), cx);
    });
    cx.run_until_parked();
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

/// The words chosen in a field keep a lighter mark when the keyboard goes to
/// another one; on a phone, where nobody comes back to them, they have none
/// (X-r5and-1: a new entry's title looked marked).
#[gpui::test]
fn a_phones_field_shows_no_selection_while_nobody_writes_in_it(cx: &mut TestAppContext) {
    let (field, cx) = cx.add_window_view(|window, cx| {
        TextField::new("title", window, cx)
            .bare()
            .with_text("新条目")
    });
    let mut marks = |phone: bool, selected: bool| {
        cx.update(|window, cx| {
            cx.set_global(ThemeSettings {
                phone,
                ..Default::default()
            });
            field.update(cx, |f, cx| {
                f.set_text("新条目", cx);
                if selected {
                    f.select_all_text(cx);
                }
            });
            window.refresh();
        });
        cx.run_until_parked();
        cx.update(|window, _| window.painted_quads().len())
    };
    assert_eq!(marks(false, true), marks(false, false) + 1);
    assert_eq!(marks(true, true), marks(true, false));
}

/// A line longer than its field shows the part the caret is in. On a phone,
/// where most are, that is only while it is written in: otherwise it is read
/// from its beginning.
#[gpui::test]
fn a_phones_line_is_read_from_its_beginning(cx: &mut TestAppContext) {
    struct Narrow(Entity<TextField>);
    impl Render for Narrow {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(120.0)).child(self.0.clone())
        }
    }
    let (host, cx) = cx.add_window_view(|window, cx| {
        Narrow(cx.new(|cx| {
            TextField::new("about", window, cx)
                .bare()
                .with_text("小说的一章，包含梗概、写作状态、正文和情节规划。")
        }))
    });
    let field = host.read_with(cx, |h, _| h.0.clone());
    // Where the first character is, from the field's left edge.
    let first = |cx: &mut gpui::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            let at = gpui::Bounds::new(point(px(0.0), px(0.0)), gpui::size(px(120.0), px(20.0)));
            let first = field.update(cx, |f, cx| f.bounds_for_range(0..1, at, window, cx));
            f32::from(first.unwrap().left())
        })
    };
    assert!(first(cx) < -40.0, "a desktop's shows its end, as it did");
    let phone = |on: bool, cx: &mut gpui::VisualTestContext| {
        cx.update(|window, cx| {
            cx.set_global(ThemeSettings {
                phone: on,
                ..Default::default()
            });
            window.refresh();
        });
    };
    phone(true, cx);
    assert!(first(cx) >= 0.0);
    cx.update(|window, cx| {
        window.activate_window();
        window.focus(&field.focus_handle(cx), cx);
    });
    assert!(first(cx) < -40.0, "written in, it shows the caret");
    cx.update(|window, cx| window.blur(cx));
    assert!(first(cx) >= 0.0);
}

/// Tab walks a form's fields in order and round again, ⇧Tab the other way,
/// single- and multi-line alike; no field takes a tab character, in a form or
/// by itself.
#[gpui::test]
fn tab_walks_the_fields_of_a_form(cx: &mut TestAppContext) {
    struct Form {
        name: Entity<TextField>,
        about: Entity<TextArea>,
        mail: Entity<TextField>,
        alone: Entity<TextField>,
    }
    impl Render for Form {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let stops = [
                self.name.focus_handle(cx),
                self.about.focus_handle(cx),
                self.mail.focus_handle(cx),
            ];
            div()
                .size_full()
                .child(
                    tab_through(div(), stops)
                        .child(self.name.clone())
                        .child(self.about.clone())
                        .child(self.mail.clone()),
                )
                .child(self.alone.clone())
        }
    }
    cx.update(|cx| cx.bind_keys(dr_ui::input::bindings()));
    let (host, cx) = cx.add_window_view(|window, cx| Form {
        name: cx.new(|cx| TextField::new("name", window, cx)),
        about: cx.new(|cx| TextArea::new("about", window, cx)),
        mail: cx.new(|cx| TextField::new("mail", window, cx)),
        alone: cx.new(|cx| TextField::new("alone", window, cx)),
    });
    let handles = host.read_with(cx, |h, cx| {
        [
            h.name.focus_handle(cx),
            h.about.focus_handle(cx),
            h.mail.focus_handle(cx),
            h.alone.focus_handle(cx),
        ]
    });
    let at = |cx: &mut gpui::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, _| handles.iter().position(|h| h.is_focused(window)))
    };
    cx.update(|window, cx| {
        window.activate_window();
        window.focus(&handles[0], cx);
    });
    cx.run_until_parked();
    let tab = |shift: bool, cx: &mut gpui::VisualTestContext| {
        let keystroke = gpui::Keystroke {
            modifiers: gpui::Modifiers {
                shift,
                ..Default::default()
            },
            key: "tab".into(),
            key_char: Some("\t".into()),
        };
        cx.update(|window, cx| window.dispatch_keystroke(keystroke, cx));
    };
    for expected in [1, 2, 0, 1] {
        tab(false, cx);
        assert_eq!(at(cx), Some(expected));
    }
    for expected in [0, 2, 1] {
        tab(true, cx);
        assert_eq!(at(cx), Some(expected));
    }
    cx.update(|window, cx| window.focus(&handles[3], cx));
    cx.run_until_parked();
    tab(false, cx);
    assert_eq!(at(cx), Some(3), "a field by itself keeps the caret");
    host.read_with(cx, |h, cx| {
        for text in [
            h.name.read(cx).text(),
            h.about.read(cx).text(),
            h.mail.read(cx).text(),
            h.alone.read(cx).text(),
        ] {
            assert_eq!(text, "");
        }
    });
}
