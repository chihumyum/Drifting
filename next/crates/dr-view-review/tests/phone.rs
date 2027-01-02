//! The Review tab on a phone (docs/rust-rewrite/phone.md), under a finger:
//! a card's words tapped are written in as they stand, beside them it goes to
//! its passage, and a held one opens its actions; the button by its ring has
//! it on a page of its own, turned by a finger. How wide the panel stands
//! has no say in it.
//!
//! On GPUI's test platform, with raw touches its own recognizer reads.
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

use dr_model::kind::CommentStatus;
use dr_view_review::{OriginFilter, ReviewView, v3::Target, v3_panel};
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
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let opened = self.opened.clone();
        // As the shell has it: over the keyboard.
        let root = div().id("root").size_full().pb(px(dr_ui::touch::foot(cx)));
        root.child(v3_panel::panel(
            ID,
            &self.book,
            self.target.clone(),
            dr_i18n::Locale::En,
            dr_i18n::Platform::Mac,
            Rc::new(move |t, _, _| opened.borrow_mut().push(t)),
            Rc::new(|_| Some(dr_ui::sand::Kind::Element)),
            cx,
        ))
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

/// On a card, off its words: over them stand its place and its passage's.
fn beside(words: Bounds<Pixels>) -> Point<Pixels> {
    point(words.left() + px(20.0), words.top() - px(12.0))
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

/// Every comment the list has, in its order.
fn listed(view: &Entity<ReviewView>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |v, _| {
        let listing = v.listing();
        let items = listing.open.iter().flat_map(|g| &g.items);
        items.map(|c| c.id.clone()).collect()
    })
}

/// The button beside a card's ring.
fn to_page(cx: &mut VisualTestContext, id: &str) {
    let at = bounds(cx, format!("{ID}-card-page-{id}")).expect("its card is in sight");
    assert!(at.size.width >= px(44.0) && at.size.height >= px(44.0));
    tap(cx, at.center());
    pump(cx);
    pump(cx);
    assert_eq!(
        view_of(cx).read_with(cx, |v, _| v.page_in_sight().map(str::to_owned)),
        Some(id.to_owned())
    );
}

fn view_of(cx: &mut VisualTestContext) -> Entity<ReviewView> {
    cx.update(|_, cx| dr_view_review::view(ID, cx).unwrap())
}

/// The way back over the pages.
fn to_list(cx: &mut VisualTestContext) {
    let back = cx.debug_bounds("review-pages-back").expect("the way back");
    tap(cx, back.center());
    pump(cx);
    pump(cx);
}

/// Filled, the comment on a page of its own that the list has first.
fn first_page(view: &Entity<ReviewView>, cx: &mut VisualTestContext) -> String {
    fill(cx, true);
    let id = listed(view, cx)[0].clone();
    to_page(cx, &id);
    id
}

/// Under the row with the way back.
fn whole_page(cx: &mut VisualTestContext) {
    let shown = cx.debug_bounds("review-page").unwrap();
    let back = cx.debug_bounds("review-pages-back").unwrap();
    assert!(shown.top() >= back.bottom() && back.top() >= px(0.0));
    assert_eq!((shown.size.width, shown.bottom()), (px(FULL.0), px(FULL.1)));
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

    tap(cx, beside(words));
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
fn a_comment_on_a_page_of_its_own_is_turned_by_a_finger(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, opened, cx) = open(cx, &f);
    let all = listed(&view, cx);
    assert_eq!(all.len(), 4);
    assert_eq!(first_page(&view, cx), all[0]);
    assert!(body(cx, &all[0]).is_some());
    whole_page(cx);

    // A small push springs back; past half it goes to the next.
    swipe(cx, (200.0, 400.0), (0.0, -120.0));
    assert_eq!(page(&view, cx), Some(all[0].clone()));
    swipe(cx, (200.0, 600.0), (0.0, -400.0));
    assert_eq!(page(&view, cx), Some(all[1].clone()));
    // A tap right after a turn counts.
    let placed = |id: &String| *id != f.floating;
    if !placed(&all[1]) {
        swipe(cx, (200.0, 200.0), (0.0, 400.0));
    }
    let locate = cx.debug_bounds("review-page-original").unwrap();
    assert!(locate.size.height >= px(44.0) && locate.right() <= px(FULL.0));
    tap(cx, locate.center());
    assert_eq!(opened.borrow().len(), 1);

    // Nothing before the first, nothing after the last.
    for _ in 0..3 {
        swipe(cx, (200.0, 200.0), (0.0, 400.0));
    }
    assert_eq!(page(&view, cx), Some(all[0].clone()));
    for _ in 0..5 {
        swipe(cx, (200.0, 600.0), (0.0, -400.0));
    }
    assert_eq!(page(&view, cx), Some(all[3].clone()));
    to_list(cx);
    assert_eq!(page(&view, cx), None);
    f.ws.close();
}

/// Where the app has no Agent: none among the filters, and no button to hand
/// a comment over, in its held card or on its page.
#[gpui::test]
fn without_the_agent_a_comment_is_handed_to_nobody(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, _, cx) = open(cx, &f);
    let agent = format!("{ID}-filter-origin-{}", OriginFilter::Agent.index());
    let reader = format!("{ID}-filter-origin-{}", OriginFilter::Reader.index());
    for has in [true, false] {
        cx.update(|_, cx| dr_ui::agent::set_shown(has, cx));
        pump(cx);
        let filters = cx.debug_bounds("review-phone-filters").expect("the row");
        tap(cx, filters.center());
        assert_eq!(bounds(cx, agent.clone()).is_some(), has);
        let all = bounds(cx, reader.clone()).expect("the last of them");
        tap(cx, all.center());
        view.update(cx, |v, cx| v.set_origin_filter(OriginFilter::All, cx));
        pump(cx);

        let id = listed(&view, cx)[0].clone();
        let at = body(cx, &id).expect("its card").center();
        hold(cx, at);
        assert!(cx.debug_bounds("review-hover-card").is_some());
        assert_eq!(cx.debug_bounds("review-hover-hand-agent").is_some(), has);
        tap(cx, point(px(20.0), px(4.0)));
        pump(cx);

        to_page(cx, &id);
        assert!(body(cx, &id).is_some());
        assert!(cx.debug_bounds("review-page-resolve").is_some());
        assert_eq!(cx.debug_bounds("review-page-agent").is_some(), has);
        to_list(cx);
    }
    f.ws.close();
}

/// Wide or half, the panel shows what it showed (the author, 2026-12-30).
#[gpui::test]
fn how_wide_the_panel_stands_does_not_turn_the_list_into_pages(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, _, cx) = open(cx, &f);
    let id = listed(&view, cx)[1].clone();
    fill(cx, true);
    assert_eq!(page(&view, cx), None);
    assert!(body(cx, &id).is_some(), "it is the list still");
    fill(cx, false);

    to_page(cx, &id);
    let words = body(cx, &id).unwrap();
    assert!(words.right() <= px(HALF.0));
    fill(cx, true);
    assert_eq!(page(&view, cx), Some(id.clone()));
    // What is being written goes on too.
    let words = body(cx, &id).unwrap();
    tap(cx, words.center());
    pump(cx);
    fill(cx, false);
    assert_eq!(page(&view, cx), Some(id.clone()));
    assert_eq!(
        view.read_with(cx, |v, _| v.editing_id().map(str::to_owned)),
        Some(id)
    );
    f.ws.close();
}

/// The pages are the list's, and leaving them the list is at the last one.
#[gpui::test]
fn back_from_the_pages_the_list_is_where_the_comment_is(cx: &mut TestAppContext) {
    let f = fixture();
    for i in 0..10 {
        let input = json!({"book":f.book,"body":format!("more {i}"),
            "target":{"kind":"entry","id":f.entry},"module":"mod-prose","range":[2,8]});
        call(&f.ws, "comment.create", input);
    }
    let (view, _, cx) = open(cx, &f);
    until(cx, |cx| listed(&view, cx).len() == 14);
    let all = listed(&view, cx);
    let whole = |cx: &mut VisualTestContext, id: &str| {
        body(cx, id).is_some_and(|at| at.top() >= px(60.0) && at.bottom() <= px(HALF.1))
    };
    let first = body(cx, &all[0]).unwrap();
    to_page(cx, &all[0]);
    let number = |cx: &mut VisualTestContext| cx.debug_bounds("review-pages-number").is_some();
    assert!(number(cx));
    // Not turned, the list is as it was.
    to_list(cx);
    assert_eq!(body(cx, &all[0]), Some(first));

    to_page(cx, &all[0]);
    for _ in 0..12 {
        swipe(cx, (170.0, 600.0), (0.0, -400.0));
    }
    assert_eq!(page(&view, cx), Some(all[12].clone()));
    to_list(cx);
    assert_eq!(page(&view, cx), None);
    assert!(whole(cx, &all[12]), "{:?}", body(cx, &all[12]));

    // The system's way back is the same.
    to_page(cx, &all[12]);
    assert!(cx.update(dr_ui::touch::back));
    pump(cx);
    pump(cx);
    assert_eq!(page(&view, cx), None);
    assert!(!cx.update(dr_ui::touch::back), "nothing else is open");
    f.ws.close();
}

/// The pages are of what the list has: here the resolved ones.
#[gpui::test]
fn a_resolved_comment_has_its_page_and_is_opened_again_there(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, _, cx) = open(cx, &f);
    view.update(cx, |v, cx| v.set_done(&f.own[0], true, cx));
    until(cx, |cx| {
        view.read_with(cx, |v, _| v.listing().resolved_count == 1)
    });
    view.update(cx, |v, cx| {
        v.set_status_filter(dr_view_review::StatusFilter::Resolved, cx);
    });
    until(cx, |cx| body(cx, &f.own[0]).is_some());
    to_page(cx, &f.own[0]);
    let again = cx.debug_bounds("review-page-resolve").unwrap();
    tap(cx, again.center());
    // It was the only one: the list says there are none.
    until(cx, |cx| {
        pump(cx);
        page(&view, cx).is_none()
    });
    until(cx, |cx| {
        view.read_with(cx, |v, _| v.listing().resolved_count == 0)
    });
    assert!(cx.debug_bounds("review-pages-back").is_none());
    f.ws.close();
}

#[gpui::test]
fn a_comment_resolved_from_its_page_gives_way_to_the_next(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, _, cx) = open(cx, &f);
    first_page(&view, cx);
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
    let id = f.own[0].clone();
    to_page(cx, &id);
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
    whole_page(cx);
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
    let id = f.own[0].clone();
    to_page(cx, &id);
    cx.update(|window, cx| view.update(cx, |v, cx| v.edit(&id, window, cx)));
    pump(cx);
    assert!(cx.debug_bounds("review-sheet-editor").is_some());
    assert!(cx.debug_bounds("review-page-passage").is_some());
    assert!(!view.read_with(cx, |v, _| v.is_card_expanded(&id)));
    // Back in the list, nothing is left open.
    to_list(cx);
    assert_eq!(page(&view, cx), None);
    assert!(view.read_with(cx, |v, _| v.editing_id().is_none()));
    assert!(cx.debug_bounds("review-sheet-editor").is_none());
    f.ws.close();
}

/// In the list a comment is written in where it stands (the author,
/// 2026-12-27: 「还是不要让它变成铺满状态了，就地修改就行了」): the list
/// stays as it was around it, over the keyboard, and is there after.
#[gpui::test]
fn a_comment_in_the_list_is_written_in_where_it_stands(cx: &mut TestAppContext) {
    let f = fixture();
    for i in 0..8 {
        let input = json!({"book":f.book,"body":format!("more {i}"),
            "target":{"kind":"entry","id":f.entry},"module":"mod-prose","range":[2,8]});
        call(&f.ws, "comment.create", input);
    }
    let (view, opened, cx) = open(cx, &f);
    view.update(cx, |v, cx| v.set_current_only(true, cx));
    pump(cx);
    let editing =
        |cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.editing_id().map(str::to_owned));
    let shown: Vec<String> = view.read_with(cx, |v, _| {
        let listing = v.listing();
        let groups = listing.open.iter();
        groups
            .flat_map(|g| &g.items)
            .map(|c| c.id.clone())
            .collect()
    });
    let seen: Vec<(String, Bounds<Pixels>)> = shown
        .iter()
        .filter_map(|id| Some((id.clone(), body(cx, id)?)))
        .filter(|(_, at)| at.bottom() < px(HALF.1))
        .collect();
    assert!(seen.len() >= 3, "{seen:?}");

    let (id, was) = seen[seen.len() - 2].clone();
    tap(cx, was.center());
    pump(cx);
    assert_eq!(editing(cx), Some(id.clone()));
    assert!(opened.borrow().is_empty(), "it goes nowhere");
    assert_eq!(page(&view, cx), None, "it is the list still");
    assert!(!view.read_with(cx, |v, _| v.is_card_expanded(&id)));
    let field = cx.debug_bounds("review-sheet-editor").expect("the field");
    assert!(was.contains(&field.center()), "where its words were");
    let first = seen[0].clone();
    assert_eq!(body(cx, &first.0), Some(first.1), "and nothing else moved");

    // The keyboard comes over the list's foot: the field is brought over it.
    let room = |cx: &mut VisualTestContext, foot: f32| {
        cx.update(|_, cx| dr_ui::touch::set_room(47.0, foot, foot, cx));
        pump(cx);
        pump(cx);
        pump(cx);
    };
    assert!(field.bottom() > px(HALF.1 - 336.0), "{field:?}");
    cx.update(|_, cx| dr_ui::touch::set_room(47.0, 336.0, 336.0, cx));
    pump(cx);
    pump(cx);
    let field = cx.debug_bounds("review-sheet-editor").unwrap();
    assert!(field.bottom() <= px(HALF.1 - 336.0), "{field:?}");

    // A tap in it puts the caret there, and it is written in still.
    tap(cx, field.center());
    assert_eq!(editing(cx), Some(id.clone()));
    cx.simulate_input("!");
    assert!(written(&view, cx).unwrap().contains('!'));

    // The list is read on to its end meanwhile: it still is, and what is
    // typed then brings it back.
    for _ in 0..4 {
        swipe(cx, (170.0, 330.0), (0.0, -260.0));
    }
    assert_eq!(editing(cx), Some(id.clone()));
    let out = cx.debug_bounds("review-sheet-editor").unwrap();
    assert!(out.top() >= px(HALF.1 - 336.0), "out of sight: {out:?}");
    cx.simulate_input("?");
    pump(cx);
    pump(cx);
    pump(cx);
    assert!(written(&view, cx).unwrap().contains('?'));
    let field = cx.debug_bounds("review-sheet-editor").unwrap();
    assert!(
        field.top() >= px(0.0) && field.bottom() <= px(HALF.1 - 336.0),
        "{field:?}"
    );

    // Another one's words: that one is written in.
    let other = shown.iter().find_map(|other| {
        let at = (*other != id).then(|| body(cx, other)).flatten()?;
        (at.top() > px(60.0) && at.bottom() < px(HALF.1 - 336.0)).then(|| (other.clone(), at))
    });
    let (other, at) = other.expect("another in sight");
    tap(cx, at.center());
    pump(cx);
    assert_eq!(editing(cx), Some(other.clone()));

    // Beside them it is done, and the tap does nothing more.
    let field = cx.debug_bounds("review-sheet-editor").unwrap();
    tap(cx, beside(field));
    room(cx, 0.0);
    assert_eq!(editing(cx), None);
    assert!(opened.borrow().is_empty());
    assert_eq!(page(&view, cx), None);
    assert!(body(cx, &other).is_some(), "it is still in sight");

    // From its actions it is the same.
    cx.update(|window, cx| view.update(cx, |v, cx| v.edit(&id, window, cx)));
    pump(cx);
    pump(cx);
    assert_eq!(editing(cx), Some(id.clone()));
    assert_eq!(page(&view, cx), None);
    let field = cx.debug_bounds("review-sheet-editor").expect("in sight");
    assert!(field.top() >= px(0.0) && field.bottom() <= px(HALF.1));
    tap(cx, beside(field));
    pump(cx);

    // A resolved one too: the list alone has it.
    view.update(cx, |v, cx| {
        v.set_done(&id, true, cx);
        v.set_status_filter(dr_view_review::StatusFilter::Resolved, cx);
    });
    until(cx, |cx| {
        view.read_with(cx, |v, _| v.listing().resolved_count == 1) && body(cx, &id).is_some()
    });
    let at = body(cx, &id).unwrap();
    tap(cx, at.center());
    pump(cx);
    assert_eq!(editing(cx), Some(id));
    assert_eq!(page(&view, cx), None);
    f.ws.close();
}

#[gpui::test]
fn a_page_shows_the_paragraphs_around_the_comments_own(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, _, cx) = open(cx, &f);
    fill(cx, true);
    to_page(cx, &f.own[0]);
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
    // By hand: so long a card has its ring over the window.
    let id = f.own[0].clone();
    view.update(cx, |v, cx| v.open_page(&id, cx));
    pump(cx);
    pump(cx);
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
