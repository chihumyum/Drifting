//! Read-only text the pointer selects across pieces of one group, by
//! characters and by words, and copies as plain text without its icons;
//! a press on a link opens it and selects nothing (M31, 2026-12-17).
use std::{cell::RefCell, rc::Rc};

use dr_ui::{
    sand::Icon,
    selectable::{Joint, TextSelection, selectable},
};
use gpui::{
    Context, FocusHandle, HighlightStyle, InteractiveElement as _, IntoElement, Modifiers,
    MouseButton, MouseDownEvent, MouseUpEvent, ParentElement as _, Render, Styled as _,
    TestAppContext, VisualTestContext, Window, div, point, px,
};

/// Four no-break spaces (two bytes each) hold the icon's room.
const LINK: &str = "\u{a0}\u{a0}\u{a0}\u{a0}open me";
const SLOT: usize = 8;

struct Host {
    selection: TextSelection,
    opened: Rc<RefCell<u32>>,
}

impl Render for Host {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sel = &self.selection;
        let piece = |n: usize, text: &'static str, joint: Joint| {
            div()
                .debug_selector(move || format!("piece-{n}"))
                .child(selectable(("piece", n), text).in_selection(sel, "group", n, joint))
        };
        let opened = self.opened.clone();
        let accent = dr_ui::Theme::of(window, cx).palette.accent.solid();
        div()
            .track_focus(sel.focus_handle())
            .w(px(320.))
            .text_size(px(14.))
            .line_height(px(22.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(piece(0, "alpha beta gamma", Joint::Block))
            .child(piece(1, "list one", Joint::Block))
            .child(piece(2, "list two", Joint::Line))
            .child(
                div()
                    .flex()
                    .child(div().w(px(120.)).child(piece(3, "cell a", Joint::Block)))
                    .child(div().w(px(120.)).child(piece(4, "cell b", Joint::Cell))),
            )
            .child(
                div().debug_selector(|| "piece-5".into()).child(
                    selectable(("piece", 5usize), LINK)
                        .highlights([(SLOT..LINK.len(), HighlightStyle::default())])
                        .icon(0..SLOT, Icon::ArrowOut, accent)
                        .link(0..LINK.len(), move |_, _| *opened.borrow_mut() += 1)
                        .in_selection(sel, "group", 5, Joint::Block),
                ),
            )
    }
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

fn open(cx: &mut TestAppContext) -> (gpui::Entity<Host>, &mut VisualTestContext) {
    cx.update(|cx| dr_ui::init(cx).unwrap());
    let (host, cx) = cx.add_window_view(|_, cx| Host {
        selection: TextSelection::new(cx.focus_handle()),
        opened: Rc::default(),
    });
    cx.update(|window, _| window.activate_window());
    draw(cx);
    (host, cx)
}

fn bounds(cx: &mut VisualTestContext, n: usize) -> gpui::Bounds<gpui::Pixels> {
    cx.debug_bounds(Box::leak(format!("piece-{n}").into_boxed_str()))
        .expect("piece drawn")
}

fn drag(
    cx: &mut VisualTestContext,
    from: gpui::Point<gpui::Pixels>,
    to: gpui::Point<gpui::Pixels>,
) {
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    draw(cx);
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    draw(cx);
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    draw(cx);
}

fn selected(host: &gpui::Entity<Host>, cx: &mut VisualTestContext) -> Option<String> {
    host.read_with(cx, |h, _| h.selection.selected_text())
}

fn focus(host: &gpui::Entity<Host>, cx: &mut VisualTestContext) -> FocusHandle {
    host.read_with(cx, |h, _| h.selection.focus_handle().clone())
}

#[gpui::test]
fn a_drag_selects_across_pieces_and_copies_them_joined(cx: &mut TestAppContext) {
    let (host, cx) = open(cx);
    assert_eq!(selected(&host, cx), None);
    let first = bounds(cx, 0);
    let list = bounds(cx, 2);
    // From before the first word to past the end of the second list item.
    drag(
        cx,
        point(first.left() + px(0.5), first.top() + px(11.)),
        point(list.right() - px(1.), list.top() + px(11.)),
    );
    assert_eq!(
        selected(&host, cx).as_deref(),
        Some("alpha beta gamma\n\nlist one\nlist two")
    );
    // The press gave the keyboard to the host's focus (where it copies).
    let handle = focus(&host, cx);
    assert!(cx.update(|window, _| handle.is_focused(window)));
    assert!(cx.update(|_, cx| host.read(cx).selection.clone().copy(cx)));
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
        Some("alpha beta gamma\n\nlist one\nlist two")
    );

    // Back up the group: table cells are joined by a tab, and the drag ends
    // may run the other way.
    let b = bounds(cx, 4);
    let one = bounds(cx, 1);
    drag(
        cx,
        point(b.right() - px(1.), b.top() + px(11.)),
        point(one.left() + px(0.5), one.top() + px(11.)),
    );
    assert_eq!(
        selected(&host, cx).as_deref(),
        Some("list one\nlist two\n\ncell a\tcell b")
    );

    // A press without a drag selects nothing.
    cx.simulate_click(
        point(first.left() + px(4.), first.top() + px(11.)),
        Modifiers::none(),
    );
    draw(cx);
    assert_eq!(selected(&host, cx), None);
    assert!(!cx.update(|_, cx| host.read(cx).selection.clone().copy(cx)));
}

#[gpui::test]
fn a_double_press_selects_a_word_and_shift_extends(cx: &mut TestAppContext) {
    let (host, cx) = open(cx);
    let first = bounds(cx, 0);
    let at = point(first.left() + px(3.), first.top() + px(11.));
    cx.simulate_event(MouseDownEvent {
        position: at,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 2,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        position: at,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 2,
    });
    draw(cx);
    assert_eq!(selected(&host, cx).as_deref(), Some("alpha"));
    // Shift and a press on the next piece extend from the same anchor.
    let one = bounds(cx, 1);
    cx.simulate_click(
        point(one.right() - px(1.), one.top() + px(11.)),
        Modifiers::shift(),
    );
    draw(cx);
    assert_eq!(
        selected(&host, cx).as_deref(),
        Some("alpha beta gamma\n\nlist one")
    );
}

#[gpui::test]
fn a_link_opens_selects_nothing_and_its_icon_is_not_copied(cx: &mut TestAppContext) {
    let (host, cx) = open(cx);
    let link = bounds(cx, 5);
    cx.simulate_click(
        point(link.left() + px(24.), link.top() + px(11.)),
        Modifiers::none(),
    );
    draw(cx);
    assert_eq!(*host.read_with(cx, |h, _| h.opened.clone()).borrow(), 1);
    assert_eq!(selected(&host, cx), None);
    // Selected from the piece before, the link's words come without the
    // spaces that hold its icon.
    let b = bounds(cx, 4);
    drag(
        cx,
        point(b.left() + px(0.5), b.top() + px(11.)),
        point(link.right() - px(1.), link.bottom() - px(2.)),
    );
    assert_eq!(selected(&host, cx).as_deref(), Some("cell b\n\nopen me"));
}
