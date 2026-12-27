//! The line being written in stays over a phone's keyboard
//! ([`dr_ui::touch::in_sight`]).

use std::time::{Duration, Instant};

use dr_ui::{
    anim,
    components::scroll_y,
    input::{TextArea, TextField},
    theme::ThemeSettings,
    touch,
};
use gpui::{
    AppContext as _, Bounds, Context, Entity, FocusHandle, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Render, ScrollDelta, ScrollEvent, Styled as _,
    TestAppContext, TouchPhase, VisualTestContext, Window, div, point, px, size,
};

const W: f32 = 393.0;
const H: f32 = 852.0;
const HEAD: f32 = 100.0;
const HOME: f32 = 34.0;
const KEYBOARD: f32 = 336.0;

/// Twelve lines of a form, a long text under them, in a page's scroller.
struct Form {
    fields: Vec<Entity<TextField>>,
    words: Entity<TextArea>,
    edge: f32,
    covered: f32,
}

const NAMES: [&str; 12] = [
    "f0", "f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11",
];

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        touch::set_room(47.0, self.edge, self.edge, cx);
        let rows = self.fields.iter().zip(NAMES).map(|(field, name)| {
            div()
                .debug_selector(move || name.into())
                .py(px(12.0))
                .child(field.clone())
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().flex_none().h(px(HEAD)))
            .child(
                div().flex_1().min_h_0().child(
                    touch::in_sight(
                        scroll_y("form")
                            .size_full()
                            .pb(px(self.edge + self.covered + 28.0))
                            .children(rows)
                            .child(self.words.clone()),
                    )
                    .covered(self.covered),
                ),
            )
    }
}

fn form(cx: &mut TestAppContext, still: bool) -> (Entity<Form>, &mut VisualTestContext) {
    cx.update(|cx| {
        cx.bind_keys(dr_ui::input::bindings());
        cx.set_global(ThemeSettings {
            phone: true,
            reduce_motion: Some(still),
            ..Default::default()
        });
    });
    let (view, cx) = cx.add_window_view(|window, cx| Form {
        fields: NAMES
            .iter()
            .map(|name| cx.new(|cx| TextField::new(*name, window, cx)))
            .collect(),
        words: cx.new(|cx| TextArea::new("words", window, cx)),
        edge: HOME,
        covered: 0.0,
    });
    cx.simulate_resize(size(px(W), px(H)));
    cx.update(|window, _| window.activate_window());
    pump(cx);
    (view, cx)
}

fn pump(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }
    cx.run_until_parked();
}

fn edge(view: &Entity<Form>, cx: &mut VisualTestContext, edge: f32) {
    view.update(cx, |form, cx| {
        form.edge = edge;
        cx.notify();
    });
    pump(cx);
}

fn write_in(cx: &mut VisualTestContext, focus: FocusHandle) {
    cx.update(|window, cx| focus.focus(window, cx));
    pump(cx);
}

fn field(view: &Entity<Form>, cx: &VisualTestContext, ix: usize) -> FocusHandle {
    view.read_with(cx, |form, cx| form.fields[ix].read(cx).focus_handle(cx))
}

fn row(cx: &mut VisualTestContext, ix: usize) -> Bounds<Pixels> {
    cx.debug_bounds(NAMES[ix]).unwrap()
}

/// A finger goes `by` px over the page.
fn scroll(cx: &mut VisualTestContext, by: f32) {
    cx.simulate_event(ScrollEvent {
        position: point(px(200.0), px(300.0)),
        delta: ScrollDelta::Pixels(point(px(0.0), px(by))),
        touch_phase: TouchPhase::Moved,
        ..Default::default()
    });
    pump(cx);
}

#[gpui::test]
fn a_field_under_the_keyboard_comes_up_over_it(cx: &mut TestAppContext) {
    let (view, cx) = form(cx, true);
    let low = (0..NAMES.len())
        .rev()
        .find(|ix| row(cx, *ix).bottom() < px(H - HOME) && row(cx, *ix).top() > px(H - KEYBOARD))
        .expect("a field the keyboard will cover");
    let before = row(cx, low);
    let focus = field(&view, cx, low);
    write_in(cx, focus);
    assert_eq!(row(cx, low), before, "it was in sight");
    edge(&view, cx, KEYBOARD);
    let up = row(cx, low);
    assert!(up.bottom() <= px(H - KEYBOARD), "{up:?}");
    assert!(up.bottom() > px(H - KEYBOARD - 60.0), "no further: {up:?}");

    // Another field, still under it: the page goes on.
    let focus = field(&view, cx, NAMES.len() - 1);
    write_in(cx, focus);
    let last = row(cx, NAMES.len() - 1);
    assert!(last.bottom() <= px(H - KEYBOARD), "{last:?}");

    // The first one is over the page's head by now: it comes down.
    assert!(row(cx, 0).top() < px(HEAD));
    let focus = field(&view, cx, 0);
    write_in(cx, focus);
    assert!(row(cx, 0).top() >= px(HEAD), "{:?}", row(cx, 0));
}

/// Once it is in sight the page is the finger's: what is written in may be
/// scrolled away, and stays away.
#[gpui::test]
fn a_finger_scrolls_the_field_away(cx: &mut TestAppContext) {
    let (view, cx) = form(cx, true);
    edge(&view, cx, KEYBOARD);
    let focus = field(&view, cx, 11);
    write_in(cx, focus);
    let up = row(cx, 11);
    scroll(cx, 200.0);
    let away = row(cx, 11);
    assert_eq!(away.top(), up.top() + px(200.0));
    pump(cx);
    assert_eq!(row(cx, 11), away);
}

/// In a long text it is the caret's own line, as it is written on; a button
/// over the page's foot is kept clear of too.
#[gpui::test]
fn a_long_text_keeps_its_last_line_in_sight(cx: &mut TestAppContext) {
    let (view, cx) = form(cx, true);
    view.update(cx, |form, _| form.covered = 60.0);
    edge(&view, cx, KEYBOARD);
    let words = view.read_with(cx, |form, _| form.words.clone());
    let focus = words.read_with(cx, |area, cx| area.focus_handle(cx));
    write_in(cx, focus);
    for _ in 0..30 {
        cx.simulate_input("字\n");
    }
    pump(cx);
    let caret = words.read_with(cx, |area, _| {
        area.offset_bounds(area.composer().cursor()).unwrap()
    });
    assert!(caret.bottom() <= px(H - KEYBOARD - 60.0), "{caret:?}");
    assert!(caret.top() >= px(HEAD), "{caret:?}");
}

/// The keyboard comes up a little each frame, and carries it along.
#[gpui::test]
fn the_keyboard_carries_it_up(cx: &mut TestAppContext) {
    anim::freeze(Some(Instant::now()));
    let (view, cx) = form(cx, false);
    let low = (0..NAMES.len())
        .rev()
        .find(|ix| row(cx, *ix).bottom() < px(H - HOME))
        .expect("a field over the foot");
    let focus = field(&view, cx, low);
    write_in(cx, focus);
    let mut before = row(cx, low).bottom();
    for up in [120.0, 220.0, 300.0, KEYBOARD] {
        edge(&view, cx, up);
        let now = row(cx, low).bottom();
        assert!(
            now < before && now <= px(H - up),
            "{up}: {before:?} {now:?}"
        );
        assert!(now > px(H - up - 60.0), "no further: {up}: {now:?}");
        before = now;
    }
    anim::freeze(None);
}

/// Another field takes the keys: the page glides to it, and does not jump.
#[gpui::test]
fn it_glides(cx: &mut TestAppContext) {
    let start = Instant::now();
    anim::freeze(Some(start));
    let (view, cx) = form(cx, false);
    edge(&view, cx, KEYBOARD);
    let from = row(cx, 11).top();
    let focus = field(&view, cx, 11);
    write_in(cx, focus);
    assert_eq!(row(cx, 11).top(), from, "it has not set out");
    anim::freeze(Some(start + Duration::from_millis(60)));
    pump(cx);
    let on = row(cx, 11).top();
    anim::freeze(Some(start + Duration::from_secs(1)));
    pump(cx);
    let there = row(cx, 11);
    assert!(there.top() < on && on < from, "{from:?} {on:?} {there:?}");
    assert!(there.bottom() <= px(H - KEYBOARD));
    anim::freeze(None);
}

/// A computer has no keyboard of its own on the screen: nothing moves.
#[gpui::test]
fn on_a_computer_the_page_stays(cx: &mut TestAppContext) {
    let (view, cx) = form(cx, true);
    cx.update(|_, cx| touch::set_phone(false, cx));
    pump(cx);
    let before = row(cx, 0);
    let focus = field(&view, cx, 11);
    write_in(cx, focus);
    edge(&view, cx, KEYBOARD);
    assert_eq!(row(cx, 0), before);
}
