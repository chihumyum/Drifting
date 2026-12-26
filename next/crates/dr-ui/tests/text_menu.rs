//! The system's menu over a field on a phone ([`dr_ui::text_menu`]): when a
//! finger asks for it, what it offers, and that what is taken is done.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use dr_ui::input::{TextArea, TextField};
use dr_ui::text_menu::{self, Edit, Item, Menu, System};
use dr_ui::theme::ThemeSettings;
use gpui::{
    App, AppContext as _, Bounds, ClipboardItem, Context, Entity, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, PlatformInput, Point, Render,
    Styled as _, TestAppContext, TouchEvent, TouchId, TouchPhase, VisualTestContext, Window, div,
    point, px,
};

/// The menu as last asked for, whether the touch being handled put it away,
/// and how many came.
#[derive(Clone, Default)]
struct Shown {
    menu: Rc<RefCell<Option<Menu>>>,
    up: Rc<Cell<bool>>,
    touches: Rc<Cell<usize>>,
}

impl System for Shown {
    fn show(&self, menu: Menu, _: &mut Window, _: &mut App) {
        self.menu.replace(Some(menu));
    }

    fn hide(&self, _: &mut App) {
        self.menu.take();
    }

    fn up(&self) -> bool {
        self.up.get()
    }

    fn touched(&self, _: &mut App) {
        self.touches.set(self.touches.get() + 1);
    }
}

impl Shown {
    /// What it offers, once.
    fn take(&self) -> Option<(Vec<Edit>, Menu)> {
        let menu = self.menu.take()?;
        let edits = menu.items.iter().map(|item| match item {
            Item::Edit(edit) => *edit,
            Item::Own(label) => panic!("a field has nothing of its own: {label}"),
        });
        Some((edits.collect(), menu))
    }

    fn offers(&self) -> Option<Vec<Edit>> {
        Some(self.take()?.0)
    }
}

struct Form {
    line: Entity<TextField>,
    secret: Entity<TextField>,
    words: Entity<TextArea>,
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let row = |name: &'static str| {
            div()
                .debug_selector(move || name.into())
                .w(px(300.0))
                .mt(px(40.0))
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(dr_ui::touch::lifts())
            .child(row("line").child(self.line.clone()))
            .child(row("secret").child(self.secret.clone()))
            .child(row("words").child(self.words.clone()))
    }
}

fn form(cx: &mut TestAppContext) -> (Entity<Form>, Shown, &mut VisualTestContext) {
    let shown = Shown::default();
    cx.update(|cx| {
        cx.bind_keys(dr_ui::input::bindings());
        cx.set_global(ThemeSettings {
            phone: true,
            reduce_motion: Some(true),
            ..Default::default()
        });
        text_menu::set_system(Rc::new(shown.clone()), cx);
    });
    let (view, cx) = cx.add_window_view(|window, cx| Form {
        line: cx.new(|cx| TextField::new("line", window, cx)),
        secret: cx.new(|cx| {
            TextField::new("secret", window, cx)
                .secure(true)
                .with_text("abcd")
        }),
        words: cx.new(|cx| TextArea::new("words", window, cx).with_text("月色真好")),
    });
    cx.update(|window, _| window.activate_window());
    pump(cx);
    (view, shown, cx)
}

fn pump(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

fn touch(cx: &mut VisualTestContext, phase: TouchPhase, at: Point<Pixels>) {
    cx.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::Touch(TouchEvent {
                id: TouchId(1),
                phase,
                position: at,
                ..Default::default()
            }),
            cx,
        );
    });
    pump(cx);
}

/// One tap by itself: not the second of two. GPUI counts them by the real
/// clock.
fn tap(cx: &mut VisualTestContext, at: Point<Pixels>) {
    std::thread::sleep(Duration::from_millis(420));
    touch(cx, TouchPhase::Started, at);
    touch(cx, TouchPhase::Ended, at);
}

fn hold(cx: &mut VisualTestContext, at: Point<Pixels>) {
    touch(cx, TouchPhase::Started, at);
    cx.executor().advance_clock(Duration::from_millis(700));
    pump(cx);
    touch(cx, TouchPhase::Ended, at);
}

fn at(cx: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(name).expect("the field is drawn")
}

fn copied(cx: &mut VisualTestContext, text: &str) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
}

fn take(cx: &mut VisualTestContext, menu: &Menu, edit: Edit) {
    let ix = menu
        .items
        .iter()
        .position(|item| *item == Item::Edit(edit))
        .expect("the menu has it");
    cx.update(|window, cx| (menu.take)(ix, window, cx));
    pump(cx);
}

#[gpui::test]
fn a_second_tap_on_the_caret_offers_what_was_copied(cx: &mut TestAppContext) {
    let (view, shown, cx) = form(cx);
    let line = at(cx, "line").center();
    copied(cx, "sk-01");
    tap(cx, line);
    assert!(shown.offers().is_none(), "the first tap is for writing");
    tap(cx, line);
    let (offers, menu) = shown.take().expect("the menu");
    assert_eq!(offers, [Edit::Paste], "nothing to select in an empty field");
    let row = at(cx, "line");
    assert!(row.contains(&menu.over.center()), "it is for the caret");
    take(cx, &menu, Edit::Paste);
    let field = view.read_with(cx, |form, _| form.line.clone());
    assert_eq!(field.read_with(cx, |f, _| f.text()), "sk-01");

    // 全选 comes back with what is done to a selection.
    tap(cx, point(row.right() - px(20.0), row.center().y));
    let (offers, menu) = shown.take().expect("the menu again");
    assert_eq!(offers, [Edit::Paste, Edit::SelectAll]);
    take(cx, &menu, Edit::SelectAll);
    let (offers, menu) = shown.take().expect("for the selection");
    assert_eq!(offers, [Edit::Cut, Edit::Copy, Edit::Paste]);
    take(cx, &menu, Edit::Cut);
    assert_eq!(field.read_with(cx, |f, _| f.text()), "");
}

#[gpui::test]
fn the_tap_that_puts_the_menu_away_does_not_bring_it_back(cx: &mut TestAppContext) {
    let (view, shown, cx) = form(cx);
    let line = at(cx, "line").center();
    tap(cx, line);
    shown.up.set(true);
    tap(cx, line);
    assert!(shown.offers().is_none());
    let focus = view.read_with(cx, |form, cx| form.line.focus_handle(cx));
    assert!(cx.update(|window, _| focus.is_focused(window)));
    assert_eq!(shown.touches.get(), 2, "the system hears of each touch");
    shown.up.set(false);
    tap(cx, line);
    assert!(shown.offers().is_some());
}

#[gpui::test]
fn a_held_finger_asks_at_once_and_waits_for_the_keyboard(cx: &mut TestAppContext) {
    let (view, shown, cx) = form(cx);
    let words = at(cx, "words");
    let end = point(words.left() + px(200.0), words.center().y);
    hold(cx, end);
    let area = view.read_with(cx, |form, _| form.words.clone());
    let focus = area.read_with(cx, |area, cx| area.focus_handle(cx));
    assert!(cx.update(|window, _| focus.is_focused(window)));
    assert!(shown.offers().is_none(), "the keyboard is on its way");
    cx.executor().advance_clock(Duration::from_millis(500));
    pump(cx);
    assert_eq!(shown.offers(), Some(vec![Edit::Paste, Edit::SelectAll]));

    // With the keyboard there, as the finger lifts.
    hold(cx, end);
    let (_, menu) = shown.take().expect("the menu");
    take(cx, &menu, Edit::SelectAll);
    shown.take();
    // Held on what is selected: it stays.
    hold(cx, point(words.left() + px(12.0), words.center().y));
    let (offers, menu) = shown.take().expect("the menu");
    assert_eq!(offers, [Edit::Cut, Edit::Copy, Edit::Paste]);
    copied(cx, "雨");
    take(cx, &menu, Edit::Paste);
    assert_eq!(area.read_with(cx, |area, _| area.text()), "雨");
}

#[gpui::test]
fn a_secret_is_not_offered_for_copying(cx: &mut TestAppContext) {
    let (_, shown, cx) = form(cx);
    let secret = at(cx, "secret");
    let end = point(secret.right() - px(20.0), secret.center().y);
    tap(cx, end);
    tap(cx, end);
    let (offers, menu) = shown.take().expect("the menu");
    assert_eq!(offers, [Edit::Paste, Edit::SelectAll]);
    take(cx, &menu, Edit::SelectAll);
    assert_eq!(shown.offers(), Some(vec![Edit::Paste]));
}

#[gpui::test]
fn writing_puts_the_menu_away(cx: &mut TestAppContext) {
    let (view, shown, cx) = form(cx);
    for name in ["line", "words"] {
        let row = at(cx, name);
        let end = point(row.right() - px(20.0), row.center().y);
        tap(cx, end);
        tap(cx, end);
        assert!(shown.menu.borrow().is_some(), "{name}: the menu");
        cx.simulate_input("雨");
        assert!(shown.offers().is_none(), "{name}: written past");
    }
    let (line, words) = view.read_with(cx, |form, cx| {
        (form.line.read(cx).text(), form.words.read(cx).text())
    });
    assert_eq!((line.as_str(), words.as_str()), ("雨", "月色真好雨"));
}
