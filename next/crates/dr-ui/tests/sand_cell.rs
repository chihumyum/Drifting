//! A cell's brush frame takes no place among the cell's children, drawn or
//! not (r1206: 「选中一行时，记号和名字往左挪一格」). At rest it used to be
//! an empty box in the row, so the row's gap stood once before the first
//! thing the cell holds; selected, the frame left the row and everything in
//! the cell moved a gap to the left. Now what the cell holds stands where
//! it stood at rest, selected or not.

use dr_ui::{components::SandCell, sand::Kind, tokens::ColumnSpace};
use gpui::{
    AppContext as _, Context, InteractiveElement as _, IntoElement, Modifiers, MouseButton,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, TestAppContext,
    Window, div, point, px,
};

/// What stands first in a cell: where it is drawn says where the cell's
/// contents begin.
fn probe(tag: &'static str) -> impl IntoElement {
    div()
        .debug_selector(move || format!("{tag}-lead"))
        .size(px(4.0))
        .flex_none()
}

/// One cell in a box of its own: the box's left is the cell's.
fn place(tag: &'static str, cell: SandCell) -> impl IntoElement {
    div()
        .debug_selector(move || format!("{tag}-box"))
        .w(px(240.0))
        .child(cell.lead(probe(tag)))
}

struct Host;

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let cell = |id: &'static str, selected: bool| {
            SandCell::new(id, "第一章")
                .mark(Kind::Element)
                .selected(selected)
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(place("rest", cell("rest", false)))
            .child(place("selected", cell("selected", true)))
            .child(place("dense-rest", cell("dense-rest", false).dense()))
            .child(place(
                "dense-selected",
                cell("dense-selected", true).dense(),
            ))
            .child(place(
                "column-rest",
                cell("column-rest", false).column(ColumnSpace::DENSE),
            ))
            .child(place(
                "column-selected",
                cell("column-selected", true).column(ColumnSpace::DENSE),
            ))
            .child(place(
                "clear-rest",
                cell("clear-rest", false).clear_left(4.0),
            ))
            .child(place(
                "clear-selected",
                cell("clear-selected", true).clear_left(4.0),
            ))
    }
}

#[gpui::test]
fn a_selected_cell_keeps_what_it_holds_where_it_was(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Host);
    cx.run_until_parked();
    let standard = ColumnSpace::STANDARD;
    let denser = ColumnSpace::DENSE;
    // `debug_bounds` takes its selector for good: the names are spelt out.
    for (rest_box, rest_lead, selected_box, selected_lead, lead) in [
        (
            "rest-box",
            "rest-lead",
            "selected-box",
            "selected-lead",
            standard.cell_pad + standard.cell_gap,
        ),
        (
            "dense-rest-box",
            "dense-rest-lead",
            "dense-selected-box",
            "dense-selected-lead",
            8.0 + 6.0,
        ),
        (
            "column-rest-box",
            "column-rest-lead",
            "column-selected-box",
            "column-selected-lead",
            denser.cell_pad + denser.cell_gap,
        ),
        (
            "clear-rest-box",
            "clear-rest-lead",
            "clear-selected-box",
            "clear-selected-lead",
            standard.cell_pad + standard.cell_gap,
        ),
    ] {
        let mut at = |cell: &'static str, lead: &'static str| {
            let cell = cx.debug_bounds(cell).expect("drawn");
            let lead = cx.debug_bounds(lead).expect("drawn");
            f32::from(lead.origin.x - cell.origin.x)
        };
        let rest = at(rest_box, rest_lead);
        let selected = at(selected_box, selected_lead);
        assert_eq!(
            rest, lead,
            "{rest_lead}: a padding and a gap in, as it always stood at rest"
        );
        assert_eq!(selected, rest, "{selected_lead}: where it was at rest");
    }
}

/// Something to carry, over three rows.
struct Carried;

impl Render for Carried {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size(px(4.0))
    }
}

struct Rows;

impl Render for Rows {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("carry")
                    .h(px(30.0))
                    .on_drag((), |_, _, _, cx| cx.new(|_| Carried)),
            )
            .children(["one", "two", "three"].map(|id| {
                div()
                    .id(gpui::SharedString::from(format!("{id}-drag")))
                    .on_drag((), |_, _, _, cx| cx.new(|_| Carried))
                    .child(SandCell::new(id, id).on_click(|_, _, _| {}))
            }))
    }
}

/// Y-r2c-10: the rows a drag had passed kept the ring of a row pointed at.
#[gpui::test]
fn a_row_a_drag_passes_is_not_ringed(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(dr_ui::theme::ThemeSettings {
            reduce_motion: Some(true),
            ..Default::default()
        })
    });
    let (_, cx) = cx.add_window_view(|_, _| Rows);
    cx.run_until_parked();
    let none = Modifiers::none();
    let ringed = |cx: &mut gpui::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        ["one-ring", "two-ring", "three-ring"].map(|ring| cx.debug_bounds(ring).is_some())
    };
    let row = |n: f32| point(px(60.0), px(30.0 + 6.0 + n * 34.0));

    cx.simulate_mouse_move(row(1.0), None, none);
    assert_eq!(ringed(cx), [false, true, false], "pointed at");
    cx.simulate_mouse_move(point(px(60.0), px(10.0)), None, none);
    assert_eq!(ringed(cx), [false; 3]);

    cx.simulate_mouse_down(point(px(60.0), px(10.0)), MouseButton::Left, none);
    for n in [0.0, 1.0, 2.0] {
        cx.simulate_mouse_move(row(n), Some(MouseButton::Left), none);
    }
    cx.simulate_mouse_move(point(px(60.0), px(500.0)), Some(MouseButton::Left), none);
    cx.simulate_mouse_up(point(px(60.0), px(500.0)), MouseButton::Left, none);
    assert_eq!(ringed(cx), [false; 3], "passed, not pointed at");

    // Nor does the row it began on, when that is one of them.
    cx.simulate_mouse_move(row(1.0), None, none);
    assert_eq!(ringed(cx), [false, true, false]);
    cx.simulate_mouse_down(row(1.0), MouseButton::Left, none);
    for y in [1.0, 6.0, 40.0, 400.0] {
        cx.simulate_mouse_move(
            row(1.0) + point(px(0.0), px(y)),
            Some(MouseButton::Left),
            none,
        );
        cx.run_until_parked();
    }
    cx.simulate_mouse_up(point(px(60.0), px(500.0)), MouseButton::Left, none);
    cx.simulate_mouse_move(point(px(60.0), px(510.0)), None, none);
    assert_eq!(ringed(cx), [false; 3], "dragged away");
}
