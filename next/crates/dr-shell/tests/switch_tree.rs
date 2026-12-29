//! What a screen reader finds of a switch: one that turns something itself
//! is a control with its name; one drawn in a row that turns it is a picture
//! of the row, and no nameless control beside it (SET-039).

use dr_ui::components::Switch;
use gpui::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, TestAppContext, Toggled, Window, div,
};

struct Host;

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(
                Switch::new("own", true)
                    .label("Own")
                    .on_change(|_, _, _| {}),
            )
            .child(
                div()
                    .id("row")
                    .role(gpui::Role::CheckBox)
                    .aria_label("Row")
                    .aria_toggled(Toggled::True)
                    .on_click(|_, _, _| {})
                    .child(Switch::new("picture", true)),
            )
    }
}

fn boxes(v: &serde_json::Value, out: &mut Vec<Option<String>>) {
    match v {
        serde_json::Value::Object(map) => {
            if map
                .get("role")
                .and_then(|r| r.as_str())
                .is_some_and(|r| r.eq_ignore_ascii_case("checkbox"))
            {
                out.push(map.get("label").and_then(|l| l.as_str()).map(Into::into));
            }
            map.values().for_each(|v| boxes(v, out));
        }
        serde_json::Value::Array(all) => all.iter().for_each(|v| boxes(v, out)),
        _ => {}
    }
}

#[gpui::test]
fn a_switch_drawn_in_its_row_is_no_control_of_its_own(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let _ = dr_ui::init(cx);
    });
    let (_, vcx) = cx.add_window_view(|_, _| Host);
    vcx.simulate_accessibility_activation();
    for _ in 0..2 {
        vcx.run_until_parked();
        vcx.update(|window, cx| window.draw(cx).clear(cx));
    }
    let tree = vcx
        .update(|window, _| window.debug_a11y_tree_json())
        .expect("the tree");
    let mut found = Vec::new();
    boxes(&serde_json::from_str(&tree).unwrap(), &mut found);
    found.sort();
    assert_eq!(found, [Some("Own".to_owned()), Some("Row".to_owned())]);
}
