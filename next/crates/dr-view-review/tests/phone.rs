//! The Review tab on a phone (docs/rust-rewrite/phone.md), under a finger:
//! beside the paper a card's words tapped are written in on its page, beside
//! them it goes to its passage, and a held one opens its actions; filled, one
//! open comment a page, turned by a finger.
//!
//! On GPUI's test platform, with raw touches its own recognizer reads.
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

use dr_model::kind::CommentStatus;
use dr_view_review::{ReviewView, v3::Target, v3_panel};
use dr_workspace::{Actor, Workspace};
use gpui::{
    Bounds, Context, Entity, InteractiveElement, IntoElement, ParentElement, Pixels, PlatformInput,
    Point, Render, Styled, TestAppContext, TouchEvent, TouchId, TouchPhase, VisualTestContext,
    Window, div, point, px, size,
};
use serde_json::{Value, json};

const HALF: (f32, f32) = (341.0, 700.0);
const FULL: (f32, f32) = (393.0, 700.0);
const ID: &str = "phone-review";

fn call(ws: &Workspace, name: &str, input: Value) -> Value {
    ws.call(&Actor::User, name, input).unwrap()["output"].clone()
}

struct Root {
    book: String,
    target: Option<Target>,
    opened: Rc<RefCell<Vec<Target>>>,
    filling: Filling,
}

/// The panel asked for the column to fill.
type Filling = Rc<std::cell::Cell<bool>>;

impl Render for Root {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let opened = self.opened.clone();
        let panel = v3_panel::panel(
            ID,
            &self.book,
            self.target.clone(),
            dr_i18n::Locale::En,
            dr_i18n::Platform::Mac,
            Rc::new(move |t, _, _| opened.borrow_mut().push(t)),
            Rc::new(|_| Some(dr_ui::sand::Kind::Element)),
            cx,
        );
        let filling = self.filling.clone();
        v3_panel::set_fill(ID, Some(Rc::new(move |_, _| filling.set(true))), cx);
        div().id("root").size_full().child(panel)
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    ws: Workspace,
    book: String,
    /// The entry on the paper, and its two comments; then one elsewhere
    /// and one of no place.
    entry: String,
    own: [String; 2],
    other: String,
    floating: String,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let ws = Workspace::open_dir(dir.path(), "0.2.0-dev").unwrap();
    let seed = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    let book = seed.books[0].book_id().to_string();
    seed.write_to(ws.library()).unwrap();
    for c in call(&ws, "comment.list", json!({"book":book}))
        .as_array()
        .unwrap()
    {
        // A checklist item's comment is its item's: ticked, it is resolved.
        let (name, input) = if c["origin"] == "task" {
            let input = json!({"book":book,"id":c["id"],"status":"resolved"});
            ("comment.update", input)
        } else {
            ("comment.delete", json!({"book":book,"id":c["id"]}))
        };
        call(&ws, name, input);
    }
    let chapters: Vec<String> = call(&ws, "entry.list", json!({"book":book,"all":true}))
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["template"] == "tpl-chapter")
        .map(|e| e["id"].as_str().unwrap().to_owned())
        .collect();
    let make = |input: Value| {
        call(&ws, "comment.create", input)["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let on = |chapter: &str, body: &str| {
        make(
            json!({"book":book,"body":body,"target":{"kind":"entry","id":chapter},"module":"mod-prose","range":[2,8]}),
        )
    };
    let floating = make(json!({"book":book,"body":"floating"}));
    let other = on(&chapters[0], "elsewhere");
    let own = [on(&chapters[1], "first"), on(&chapters[1], "second")];
    Fixture {
        _dir: dir,
        ws,
        book: book.clone(),
        entry: chapters[1].clone(),
        own,
        other,
        floating,
    }
}

fn pump(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

fn until(cx: &mut VisualTestContext, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.executor().advance_clock(Duration::from_millis(30));
        pump(cx);
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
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

fn swipe(cx: &mut VisualTestContext, from: (f32, f32), by: (f32, f32)) {
    let at = |t: f32| point(px(from.0 + by.0 * t), px(from.1 + by.1 * t));
    touch(cx, TouchPhase::Started, at(0.0));
    for i in 1..=8 {
        touch(cx, TouchPhase::Moved, at(i as f32 / 8.0));
    }
    // It rests before it leaves: a push, not a flick.
    std::thread::sleep(Duration::from_millis(90));
    touch(cx, TouchPhase::Ended, at(1.0));
}

fn tap(cx: &mut VisualTestContext, at: Point<Pixels>) {
    touch(cx, TouchPhase::Started, at);
    touch(cx, TouchPhase::Ended, at);
}

fn hold(cx: &mut VisualTestContext, at: Point<Pixels>) {
    touch(cx, TouchPhase::Started, at);
    cx.executor().advance_clock(Duration::from_millis(700));
    pump(cx);
    touch(cx, TouchPhase::Ended, at);
}

fn bounds(cx: &mut VisualTestContext, selector: String) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(Box::leak(selector.into_boxed_str()))
}

fn body(cx: &mut VisualTestContext, id: &str) -> Option<Bounds<Pixels>> {
    bounds(cx, format!("{ID}-card-body-{id}"))
}

type Opened = Rc<RefCell<Vec<Target>>>;

fn open<'a>(
    cx: &'a mut TestAppContext,
    f: &Fixture,
) -> (Entity<ReviewView>, Opened, &'a mut VisualTestContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_ui::touch::set_phone(true, cx);
        dr_ui::theme::set_reduce_motion(Some(true), cx);
        dr_view_review::init(Some(f.ws.clone()), cx);
    });
    let opened: Opened = Rc::default();
    let root = {
        let (book, opened) = (f.book.clone(), opened.clone());
        let target = Some(Target::Entry {
            id: f.entry.clone(),
            module: Some("mod-prose".into()),
        });
        move |_: &mut Window, _: &mut Context<Root>| Root {
            book,
            target,
            opened,
            filling: Rc::default(),
        }
    };
    let (_root, cx) = cx.add_window_view(root);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(HALF.0), px(HALF.1)));
    let view = cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        dr_view_review::view(ID, cx).unwrap()
    });
    until(cx, |cx| {
        view.read_with(cx, |v, _| !v.listing().open.is_empty())
    });
    (view, opened, cx)
}

fn fill(cx: &mut VisualTestContext, on: bool) {
    let (w, h) = if on { FULL } else { HALF };
    cx.simulate_resize(size(px(w), px(h)));
    cx.update(|_, cx| v3_panel::set_fill_width(ID, on.then_some(w), cx));
    pump(cx);
    pump(cx);
}

fn page(view: &Entity<ReviewView>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |v, _| v.page_in_sight().map(str::to_owned))
}

#[gpui::test]
fn a_card_tapped_goes_to_its_place_and_a_held_one_opens_its_actions(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, opened, cx) = open(cx, &f);
    view.update(cx, |v, cx| v.set_current_only(true, cx));
    pump(cx);
    let words = body(cx, &f.own[0]).expect("the current entry's comment is listed");
    assert!(body(cx, &f.other).is_none(), "another entry's is not");
    assert!(words.right() <= px(HALF.0));

    // Beside its words: over them stand its place and the passage's.
    let at = point(words.left() + px(20.0), words.top() - px(12.0));
    tap(cx, at);
    assert_eq!(opened.borrow().len(), 1);
    assert!(view.read_with(cx, |v, _| v.editing_id().is_none()));

    // Held: what can be done about it, and the lift taps nothing.
    hold(cx, words.center());
    assert!(cx.debug_bounds("review-hover-card").is_some());
    assert_eq!(opened.borrow().len(), 1);
    tap(cx, point(px(20.0), px(4.0)));
    pump(cx);

    // The ring resolves it, from beside it too.
    let ring = bounds(cx, format!("{ID}-card-check-{}", f.own[0]));
    let ring = ring.expect("the ring");
    tap(cx, point(ring.right() + px(8.0), ring.center().y));
    until(cx, |cx| {
        view.read_with(cx, |v, _| v.listing().resolved_count == 1)
    });
    assert_eq!(opened.borrow().len(), 1);
    f.ws.close();
}

#[gpui::test]
fn the_row_over_the_list_holds_the_filters_in_a_card(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, _, cx) = open(cx, &f);
    assert_eq!(
        view.read_with(cx, |v, _| v.status_filter()),
        dr_view_review::StatusFilter::Open,
        "what is settled is out of the way"
    );
    let filters = cx.debug_bounds("review-phone-filters").expect("the row");
    assert!(filters.right() <= px(HALF.0));
    assert!(filters.size.height >= px(44.0));
    tap(cx, filters.center());
    let row = bounds(cx, format!("{ID}-filter-sort-oldest")).expect("the card of filters");
    assert!(row.size.height >= px(44.0));
    tap(cx, row.center());
    pump(cx);
    assert!(bounds(cx, format!("{ID}-filter-sort-oldest")).is_none());
    assert_eq!(
        view.read_with(cx, |v, _| v.sort_order()),
        dr_view_review::SortOrder::Oldest
    );
    view.update(cx, |v, cx| v.set_current_only(false, cx));
    pump(cx);
    assert!(body(cx, &f.other).is_some());

    // A new comment is written at the list's head: wherever the list is,
    // its field comes into sight.
    swipe(cx, (200.0, 600.0), (0.0, -300.0));
    let plus = point(px(HALF.0) - px(30.0), filters.center().y);
    tap(cx, plus);
    pump(cx);
    let field = cx
        .debug_bounds("review-new-comment")
        .expect("the field is in sight");
    assert!(field.top() >= filters.bottom() && field.bottom() <= px(HALF.1));

    // The names 「@」 offers stand clear of the line and of the keyboard, and
    // scroll there.
    cx.update(|_, cx| dr_ui::touch::set_room(47.0, 336.0, 336.0, cx));
    pump(cx);
    cx.simulate_input("@");
    until(cx, |cx| cx.debug_bounds("dr-editor-picker-rows").is_some());
    let names = cx.debug_bounds("dr-editor-picker-rows").unwrap();
    assert!(names.size.height >= px(44.0));
    assert!(names.top() > field.top() && names.bottom() <= px(HALF.1 - 336.0));
    f.ws.close();
}

#[gpui::test]
fn filled_it_is_one_open_comment_a_page_turned_by_a_finger(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, opened, cx) = open(cx, &f);
    assert_eq!(page(&view, cx), None);
    fill(cx, true);
    // The entry on the paper first, then the others.
    let first = page(&view, cx).expect("a page");
    assert!(f.own.contains(&first));
    assert!(body(cx, &first).is_some());
    let shown = cx.debug_bounds("review-page").unwrap();
    assert_eq!(shown.size, size(px(FULL.0), px(FULL.1)));

    // A small push springs back; past half it goes to the next.
    swipe(cx, (200.0, 400.0), (0.0, -120.0));
    assert_eq!(page(&view, cx), Some(first.clone()));
    swipe(cx, (200.0, 600.0), (0.0, -400.0));
    let second = page(&view, cx).unwrap();
    assert!(f.own.contains(&second) && second != first);
    // A tap right after a turn counts.
    let locate = cx.debug_bounds("review-page-original").unwrap();
    assert!(locate.size.height >= px(44.0) && locate.right() <= px(FULL.0));
    tap(cx, locate.center());
    assert_eq!(opened.borrow().len(), 1);

    swipe(cx, (200.0, 200.0), (0.0, 400.0));
    assert_eq!(page(&view, cx), Some(first));
    // Nothing before the first.
    swipe(cx, (200.0, 200.0), (0.0, 400.0));
    assert!(page(&view, cx).is_some_and(|id| f.own.contains(&id)));
    for _ in 0..3 {
        swipe(cx, (200.0, 600.0), (0.0, -400.0));
    }
    let last = page(&view, cx).unwrap();
    assert!(last == f.other || last == f.floating);
    fill(cx, false);
    assert_eq!(page(&view, cx), None);
    f.ws.close();
}

#[gpui::test]
fn a_comment_resolved_from_its_page_gives_way_to_the_next(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, _, cx) = open(cx, &f);
    fill(cx, true);
    for left in (0..4).rev() {
        let at = page(&view, cx).unwrap();
        let resolve = cx.debug_bounds("review-page-resolve").unwrap();
        assert!(resolve.size.height >= px(44.0));
        tap(cx, resolve.center());
        until(cx, |cx| page(&view, cx).as_deref() != Some(at.as_str()));
        until(cx, |cx| {
            view.read_with(cx, |v, _| {
                let open = v.v3_snapshot().unwrap().items.iter();
                open.filter(|i| i.comment.status == CommentStatus::Open)
                    .count()
                    == left
            })
        });
    }
    assert_eq!(page(&view, cx), None);
    f.ws.close();
}

/// What is written in the comment open on its page.
fn written(view: &Entity<ReviewView>, cx: &mut VisualTestContext) -> Option<String> {
    let editor = view.read_with(cx, |v, _| v.sheet_editor())?;
    Some(editor.read_with(cx, |e, cx| e.text(cx)))
}

#[gpui::test]
fn a_tap_on_a_pages_comment_writes_in_it_and_the_page_stays(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, opened, cx) = open(cx, &f);
    fill(cx, true);
    let id = page(&view, cx).unwrap();
    let was = cx.debug_bounds("review-page-passage").expect("its passage");
    let words = body(cx, &id).unwrap();
    tap(cx, words.center());
    pump(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.editing_id().map(str::to_owned)),
        Some(id.clone())
    );
    assert!(opened.borrow().is_empty(), "it goes nowhere");
    // The row over the keyboard is for it.
    let has_row = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| dr_editor::assist::phone::comment_written(window, cx).is_some())
    };
    assert!(has_row(cx));
    let editor = cx.debug_bounds("review-sheet-editor").expect("the field");
    assert!(words.contains(&editor.center()), "where the words were");
    assert_eq!(cx.debug_bounds("review-page-passage"), Some(was));

    // The keyboard takes the page's foot: the comment is over it, the
    // passage still over the comment, and the page's buttons wait.
    cx.update(|_, cx| dr_ui::touch::set_room(47.0, 336.0, 336.0, cx));
    pump(cx);
    pump(cx);
    let editor = cx.debug_bounds("review-sheet-editor").unwrap();
    assert!(editor.bottom() <= px(FULL.1 - 336.0));
    let passage = cx.debug_bounds("review-page-passage").unwrap();
    assert!(passage.size.height >= px(70.0) && passage.bottom() <= editor.top());
    assert!(cx.debug_bounds("review-page-resolve").is_none());

    // A push does not take the page from under what is written.
    swipe(cx, (200.0, 330.0), (0.0, -300.0));
    assert_eq!(page(&view, cx), Some(id.clone()));
    assert!(view.read_with(cx, |v, _| v.editing_id().is_some()));
    cx.simulate_input("!");
    let now = written(&view, cx).unwrap();
    assert!(now.contains('!') && now.len() > 1);

    // A finger held on it has its words, not the comment's actions.
    let selected = |cx: &mut VisualTestContext| {
        let editor = view.read_with(cx, |v, _| v.sheet_editor()).unwrap();
        let prose = editor.read_with(cx, |e, _| e.prose_editor().clone());
        prose.read_with(cx, |e, _| !e.selection().is_empty())
    };
    assert!(!selected(cx));
    let editor = cx.debug_bounds("review-sheet-editor").unwrap();
    hold(cx, editor.origin + point(px(12.0), px(12.0)));
    pump(cx);
    assert!(selected(cx), "the words under it");

    // Off it, it is written: the page as it was, with the new words.
    tap(cx, point(px(200.0), px(20.0)));
    cx.update(|_, cx| dr_ui::touch::set_room(0.0, 0.0, 0.0, cx));
    pump(cx);
    pump(cx);
    assert!(view.read_with(cx, |v, _| v.editing_id().is_none()));
    assert!(!has_row(cx));
    assert_eq!(page(&view, cx), Some(id.clone()));
    let shown = cx.debug_bounds("review-page").unwrap();
    assert_eq!(shown.size, size(px(FULL.0), px(FULL.1)));
    assert!(cx.debug_bounds("review-page-resolve").is_some());
    assert!(cx.debug_bounds("review-page-passage").is_some());
    assert!(!view.read_with(cx, |v, _| v.is_card_expanded(&id)));
    until(cx, |_| {
        let all = call(&f.ws, "comment.list", json!({"book":f.book}));
        all.as_array().unwrap().iter().any(|c| {
            c["id"] == json!(id) && c["body"]["text"].as_str().is_some_and(|t| t.contains('!'))
        })
    });
    f.ws.close();
}

#[gpui::test]
fn a_comment_edited_from_its_actions_stays_a_page_too(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, _, cx) = open(cx, &f);
    fill(cx, true);
    let id = page(&view, cx).unwrap();
    cx.update(|window, cx| view.update(cx, |v, cx| v.edit(&id, window, cx)));
    pump(cx);
    assert!(cx.debug_bounds("review-sheet-editor").is_some());
    assert!(cx.debug_bounds("review-page-passage").is_some());
    assert!(!view.read_with(cx, |v, _| v.is_card_expanded(&id)));
    // Back beside the paper, nothing is left open.
    fill(cx, false);
    assert!(view.read_with(cx, |v, _| v.editing_id().is_none()));
    assert!(cx.debug_bounds("review-sheet-editor").is_none());
    f.ws.close();
}

/// In the list a comment is not written in: it goes to its page, which has
/// the window, and is written in there. A resolved one has a page as well,
/// for as long as it is in sight.
#[gpui::test]
fn a_comments_words_tapped_in_the_list_are_written_in_on_its_page(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, opened, cx) = open(cx, &f);
    let words = body(cx, &f.own[1]).unwrap();
    tap(cx, words.center());
    fill(cx, true);
    let editing =
        |cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.editing_id().map(str::to_owned));
    assert_eq!(page(&view, cx), Some(f.own[1].clone()));
    assert_eq!(editing(cx), Some(f.own[1].clone()));
    assert!(opened.borrow().is_empty(), "it goes nowhere");
    let editor = cx.debug_bounds("review-sheet-editor").expect("the field");
    assert!(editor.right() <= px(FULL.0));
    let focused = cx.update(|window, cx| {
        let editor = view.read(cx).sheet_editor().unwrap();
        gpui::Focusable::focus_handle(editor.read(cx), cx).contains_focused(window, cx)
    });
    assert!(focused);
    cx.simulate_input("!");
    assert!(written(&view, cx).unwrap().contains('!'));

    // From its actions it is the same.
    fill(cx, false);
    assert_eq!(editing(cx), None);
    let id = f.other.clone();
    cx.update(|window, cx| view.update(cx, |v, cx| v.edit(&id, window, cx)));
    fill(cx, true);
    assert_eq!(page(&view, cx), Some(f.other.clone()));
    assert_eq!(editing(cx), Some(f.other.clone()));

    // A resolved one is the last page, until another is turned to.
    fill(cx, false);
    let id = f.own[0].clone();
    view.update(cx, |v, cx| v.set_done(&id, true, cx));
    until(cx, |cx| {
        view.read_with(cx, |v, _| v.listing().resolved_count == 1)
    });
    cx.update(|window, cx| view.update(cx, |v, cx| v.edit(&id, window, cx)));
    fill(cx, true);
    assert_eq!(page(&view, cx), Some(id.clone()));
    assert_eq!(editing(cx), Some(id.clone()));
    tap(cx, point(px(200.0), px(20.0)));
    pump(cx);
    assert_eq!(editing(cx), None);
    assert_eq!(page(&view, cx), Some(id.clone()));
    swipe(cx, (200.0, 200.0), (0.0, 400.0));
    assert!(page(&view, cx).is_some_and(|at| at != id));
    pump(cx);
    for _ in 0..4 {
        swipe(cx, (200.0, 600.0), (0.0, -400.0));
        assert!(page(&view, cx).is_some_and(|at| at != id));
    }
    f.ws.close();
}

#[gpui::test]
fn a_page_shows_the_paragraphs_around_the_comments_own(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, _, cx) = open(cx, &f);
    fill(cx, true);
    until(cx, |cx| cx.debug_bounds("review-passage-1").is_some());
    let room = cx.debug_bounds("review-page-passage").unwrap();
    let own = cx.debug_bounds("review-passage-0").expect("its own");
    let next = cx.debug_bounds("review-passage-1").unwrap();
    // These comments are on the text's first words: it starts there.
    assert!(cx.debug_bounds("review-passage--1").is_none());
    assert!(own.top() >= room.top() - px(1.0));
    assert!(next.top() >= own.bottom());
    assert_eq!(own.left(), next.left());
    assert!(page(&view, cx).is_some());
    f.ws.close();
}

#[gpui::test]
fn the_line_written_in_stays_in_sight_in_a_long_comment(cx: &mut TestAppContext) {
    let f = fixture();
    let lines: Vec<String> = (0..40).map(|i| format!("line {i}")).collect();
    for id in &f.own {
        let input = json!({"book":f.book,"id":id,"body":lines.join("\n")});
        call(&f.ws, "comment.update", input);
    }
    let (view, _, cx) = open(cx, &f);
    fill(cx, true);
    let id = page(&view, cx).unwrap();
    let box_ = bounds(cx, format!("{ID}-comment-{id}")).unwrap();
    assert!(box_.size.height <= px(FULL.1 * 0.4 + 1.0), "it scrolls");
    // Edited from its actions the caret is at its end.
    cx.update(|window, cx| view.update(cx, |v, cx| v.edit(&id, window, cx)));
    let seen = |cx: &mut VisualTestContext, what: &str| {
        for _ in 0..4 {
            pump(cx);
        }
        let editor = view.read_with(cx, |v, _| v.sheet_editor()).unwrap();
        let line = editor.read_with(cx, |e, cx| e.prose_editor().read(cx).caret_bounds());
        let line = line.unwrap_or_else(|| panic!("{what}: the caret is drawn"));
        let room = bounds(cx, format!("{ID}-comment-{id}")).unwrap();
        assert!(
            line.top() >= room.top() && line.bottom() <= room.bottom(),
            "{what}: {line:?} in {room:?}"
        );
    };
    seen(cx, "opened");
    cx.update(|_, cx| dr_ui::touch::set_room(47.0, 336.0, 336.0, cx));
    seen(cx, "over the keyboard");
    cx.simulate_input("one\n");
    cx.simulate_input("two\n");
    seen(cx, "written on");
    f.ws.close();
}
