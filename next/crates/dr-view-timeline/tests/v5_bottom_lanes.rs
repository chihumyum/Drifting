//! The bottom panel's lanes after the author's 2026-12-03 smoke test, over
//! dr-testkit's tiny seed:
//!
//! - the lanes are the entries living in the level the view binds, in the
//!   left column's order, and the room stays under the last of them
//!   (2026-12-04 作者定：视图绑一个层级);
//! - one plus heads that room: it makes an entry in the bound level, with
//!   no menu, and there is no second plus for act tracks any more;
//! - a lane's buttons are on its hover card, beside its name, not over it;
//! - the lanes' paper reaches past the panel's right edge however wide it
//!   is, and a screen past the last card;
//! - a card dragged in its lanes shows only its own slab moving in them; the
//!   ghost under the hand shows only once it leaves the timeline;
//! - the panel is called the bottom panel, not the storyline timeline;
//! - something the lanes take, dragged near their bottom, scrolls them down
//!   (near their top, up), in the bar and filled (the author's answer to
//!   that round's open question, the same day);
//! - one wheel gesture scrolls one way: up and down only the lanes,
//!   sideways only the tracks (2026-12-04).

use std::{
    rc::Rc,
    time::{Duration, Instant},
};

use dr_doc::v3::novel::{TPL_CHAPTER, TPL_GROUP, TPL_STORYLINE};
use dr_shell::{
    Services, Settings, SettingsFile, ShellInfo, Workspace,
    book::Book,
    pages::{BottomHost, PageViewHost},
    settings::registry,
    v3::EntryDrag,
    workspace::FillPlace,
};
use dr_view_timeline::v3::{Timeline, model};
use dr_workspace::{Actor, Workspace as Library};
use gpui::{
    Bounds, Context, Entity, Modifiers, MouseButton, Pixels, Render, ScrollDelta, ScrollEvent,
    ScrollSource, TestAppContext, TouchPhase, VisualTestContext, Window, div, point, prelude::*,
    px, size,
};
use serde_json::{Value, json};

const VIEW: &str = "r1203-view";

fn seed() -> (tempfile::TempDir, Library, String) {
    let dir = tempfile::tempdir().unwrap();
    let store =
        dr_store::Library::open(dir.path(), dr_workspace::library_options("0.2.0-dev")).unwrap();
    let made = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    let id = made.books[0].book_id().to_string();
    made.write_to(&store).unwrap();
    store.close().unwrap();
    let lib = Library::open_dir(dir.path(), "0.2.0-dev").unwrap();
    (dir, lib, id)
}

fn call(lib: &Library, name: &str, input: Value) -> Value {
    lib.call(&Actor::User, name, input).unwrap()["output"].clone()
}

fn root_of(lib: &Library, id: &str, template: &str) -> String {
    Book::load(lib, id)
        .unwrap()
        .v3()
        .unwrap()
        .entries
        .iter()
        .find(|e| e.template.as_deref() == Some(template) && e.parent.is_none())
        .unwrap()
        .id
        .clone()
}

fn create(lib: &Library, id: &str, parent: Option<&str>, template: &str, title: &str) -> String {
    call(
        lib,
        "entry.create",
        json!({"book": id, "parent": parent, "template": template, "title": title}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// A level of the book's own for the lanes to live in, with a storyline as
/// its default template, as the left column's 「＋」 on a level row reads it.
fn lanes_home(lib: &Library, id: &str) -> String {
    let home = create(lib, id, None, TPL_GROUP, "泳道来自");
    call(
        lib,
        "entry.update",
        json!({"book": id, "id": home, "overrides": {"default_template": TPL_STORYLINE}}),
    );
    home
}

/// The view the timeline shows, bound to `level`: its lanes are the entries
/// living there.
fn view_on(lib: &Library, id: &str, level: &str) {
    call(
        lib,
        "timeline_view.put",
        json!({"book": id, "view": {"id": VIEW, "name": "Smoke view", "level": level}}),
    );
}

/// `n` storylines living in `level`, in order.
fn lines_in(lib: &Library, id: &str, level: &str, titles: &[&str]) -> Vec<String> {
    titles
        .iter()
        .map(|t| create(lib, id, Some(level), TPL_STORYLINE, t))
        .collect()
}

/// The view's lanes, in order: the entries living in the level it binds.
fn lanes_of(lib: &Library, id: &str) -> Vec<String> {
    call(lib, "timeline_view.list", json!({"book": id}))
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"] == VIEW)
        .unwrap()["lanes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l.as_str().unwrap().to_owned())
        .collect()
}

struct Host {
    timeline: Entity<Timeline>,
    workspace: Entity<Workspace>,
    drag: Option<EntryDrag>,
    leaked_scrolls: Rc<std::cell::Cell<usize>>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let leaked = self.leaked_scrolls.clone();
        div()
            .size_full()
            .flex()
            .flex_col()
            .on_scroll(move |_, _, _| leaked.set(leaked.get() + 1))
            .when_some(self.drag.clone(), |el, drag| {
                el.child(
                    div()
                        .id("r1203-drag-source")
                        .debug_selector(|| "r1203-drag-source".into())
                        .w(px(200.))
                        .h(px(30.))
                        .flex_none()
                        .on_drag(drag, |_, _, _, cx| cx.new(|_| DragPreview)),
                )
            })
            .child(div().flex_1().min_h_0().child(self.timeline.clone()))
    }
}

struct DragPreview;
impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size(px(1.))
    }
}

fn frame(cx: &mut VisualTestContext) {
    cx.update(|w, cx| w.draw(cx).clear(cx));
    cx.run_until_parked();
}

fn wait(cx: &mut VisualTestContext, done: impl Fn(&mut VisualTestContext) -> bool) {
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        frame(cx);
        if done(cx) {
            break;
        }
        assert!(Instant::now() < until, "the timeline timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn visual<'a>(
    cx: &'a mut TestAppContext,
    lib: &Library,
    id: &str,
) -> (Entity<Host>, &'a mut VisualTestContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                library: Some(lib.clone()),
                book: Some(id.to_owned()),
                ..Services::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
    });
    let book = Rc::new(Book::load(lib, id).unwrap());
    let (host, vcx) = cx.add_window_view(|w, cx| {
        let ws = cx.new(|cx| Workspace::new(w, cx));
        let host = BottomHost {
            workspace: ws.downgrade(),
            library: Some(lib.clone()),
            book_id: id.to_owned(),
            book,
        };
        Host {
            timeline: cx.new(|_| Timeline::new(&host)),
            workspace: ws,
            drag: None,
            leaked_scrolls: Rc::default(),
        }
    });
    vcx.simulate_resize(size(px(1280.0), px(720.0)));
    (host, vcx)
}

/// The timeline follows the book the workspace holds now, as the shell's
/// refresh does.
fn sync(host: &Entity<Host>, lib: &Library, id: &str, cx: &mut VisualTestContext) {
    let ws = host.read_with(cx, |h, _| h.workspace.clone());
    let target = Book::load(lib, id).unwrap().v3().unwrap().revision.clone();
    wait(cx, |cx| {
        ws.read_with(cx, |ws, _| {
            ws.book.v3().is_some_and(|b| b.revision == target)
        })
    });
    let book = ws.read_with(cx, |ws, _| ws.book.clone());
    let bottom = BottomHost {
        workspace: ws.downgrade(),
        library: Some(lib.clone()),
        book_id: id.to_owned(),
        book,
    };
    host.update(cx, |h, cx| {
        h.timeline.update(cx, |t, cx| t.refresh(&bottom, cx));
    });
    frame(cx);
    frame(cx);
}

/// Opens the timeline on [`VIEW`].
fn open_view(host: &Entity<Host>, lib: &Library, id: &str, cx: &mut VisualTestContext) {
    sync(host, lib, id, cx);
    let t = host.read_with(cx, |h, _| h.timeline.clone());
    t.update(cx, |t, cx| t.select(VIEW.into(), cx));
    sync(host, lib, id, cx);
}

fn page(host: &Entity<Host>, lib: &Library, id: &str, cx: &mut VisualTestContext) -> PageViewHost {
    let ws = host.read_with(cx, |h, _| h.workspace.clone());
    let book = ws.read_with(cx, |ws, _| ws.book.clone());
    PageViewHost {
        workspace: ws.downgrade(),
        library: lib.clone(),
        book_id: id.to_owned(),
        book,
    }
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"))
}

/// Drags `drag` from the host's drag source and lets go `offset_x` into
/// `target`, at its vertical middle.
fn drop_on(
    host: &Entity<Host>,
    drag: EntryDrag,
    target: &'static str,
    offset_x: f32,
    cx: &mut VisualTestContext,
) {
    host.update(cx, |h, cx| {
        h.drag = Some(drag);
        cx.notify();
    });
    frame(cx);
    let source = bounds(cx, "r1203-drag-source").center();
    let b = bounds(cx, target);
    let to = point(b.origin.x + px(offset_x), b.center().y);
    cx.simulate_mouse_down(source, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        source + point(px(8.), px(0.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    frame(cx);
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    frame(cx);
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    frame(cx);
    host.update(cx, |h, cx| {
        h.drag = None;
        cx.notify();
    });
    frame(cx);
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let at = bounds(cx, selector).center();
    cx.simulate_click(at, Modifiers::none());
    frame(cx);
}

/// 2026-12-04 作者定：视图绑一个层级 — what the lanes are is no longer
/// dragged in one by one (that is what 「拖进去一个 lane 后，不能再拖」 was
/// about): they are the entries living in the level the view binds, in the
/// left column's order. The room stays under the last lane, so a lane that
/// scrolls into sight is reachable; nothing is dropped into it.
#[gpui::test]
fn the_lanes_are_what_lives_in_the_bound_level_and_the_room_stays_under_the_last(
    cx: &mut TestAppContext,
) {
    let (_dir, lib, id) = seed();
    let home = lanes_home(&lib, &id);
    let storylines = root_of(&lib, &id, "tpl-storylines");
    let lines = lines_in(&lib, &id, &home, &["甲线", "乙线"]);
    view_on(&lib, &id, &home);
    let (host, cx) = visual(cx, &lib, &id);
    open_view(&host, &lib, &id, cx);
    assert_eq!(lanes_of(&lib, &id), lines);

    let room_under_the_last = |cx: &mut VisualTestContext, last: &str| {
        let last = bounds(cx, leak(format!("v3-track-{last}")));
        let room = bounds(cx, "v3-empty-lanes-drop");
        assert!(
            room.origin.y + px(0.5) >= last.bottom(),
            "{room:?} under {last:?}"
        );
        assert!(room.size.height + px(0.5) >= px(model::ROW));
    };
    room_under_the_last(cx, &lines[1]);

    // A third entry moves into that level: a third lane, last.
    let third = create(&lib, &id, Some(&storylines), TPL_STORYLINE, "丙线");
    call(
        &lib,
        "entry.move",
        json!({"book": id, "id": third, "parent": home}),
    );
    wait(cx, |_| lanes_of(&lib, &id).len() == 3);
    sync(&host, &lib, &id, cx);
    assert_eq!(lanes_of(&lib, &id)[2], third);
    room_under_the_last(cx, &third);

    // Moved out of it again: no longer a lane.
    call(
        &lib,
        "entry.move",
        json!({"book": id, "id": third, "parent": storylines}),
    );
    wait(cx, |_| lanes_of(&lib, &id).len() == 2);
    sync(&host, &lib, &id, cx);
    assert_eq!(lanes_of(&lib, &id), lines);

    // Dropping one into the room adds no lane any more.
    let drag = EntryDrag::new(page(&host, &lib, &id, cx), &third, "丙线");
    drop_on(&host, drag, "v3-empty-lanes-drop", 160.0, cx);
    sync(&host, &lib, &id, cx);
    assert_eq!(lanes_of(&lib, &id), lines);
}

/// One plus heads the room under the last lane (2026-12-04 作者定：视图绑
/// 一个层级): it makes an entry in the level the view binds, with that
/// level's default template, straight away — no menu, nothing to pick from,
/// and no second plus for act tracks.
#[gpui::test]
fn the_one_plus_heads_the_room_and_makes_an_entry_in_the_bound_level(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let home = lanes_home(&lib, &id);
    view_on(&lib, &id, &home);
    let (host, cx) = visual(cx, &lib, &id);
    open_view(&host, &lib, &id, cx);
    assert!(cx.debug_bounds("v3-timeline-lanes").is_none());
    assert!(
        cx.debug_bounds("v3-add-act-track").is_none(),
        "no act tracks any more"
    );

    // Empty: the one plus at the top left, under the ruler.
    let rail = bounds(cx, "v3-lane-rail");
    let plus = bounds(cx, "v3-add-lane");
    assert!(plus.origin.x >= rail.origin.x && plus.right() <= rail.right());
    assert!(
        plus.origin.x - rail.origin.x < px(12.0),
        "at the start of the row"
    );
    assert!(plus.origin.y > rail.origin.y + px(model::RULER - 1.0));

    // It makes the entry at once: no menu opens.
    click(cx, "v3-add-lane");
    wait(cx, |_| lanes_of(&lib, &id).len() == 1);
    assert!(cx.debug_bounds("v3-lane-new-lane").is_none());
    sync(&host, &lib, &id, cx);
    let first = lanes_of(&lib, &id)[0].clone();
    let made = call(&lib, "entry.get", json!({"book": id, "id": first}));
    assert_eq!(made["template"], TPL_STORYLINE);
    assert_eq!(made["parent"], json!(home));

    // With a lane in the view the plus is under it.
    let row = bounds(cx, leak(format!("v3-track-{first}")));
    let plus = bounds(cx, "v3-add-lane");
    assert!(plus.origin.y + px(0.5) >= row.bottom(), "the plus under");

    // A second one goes under the first.
    click(cx, "v3-add-lane");
    wait(cx, |_| lanes_of(&lib, &id).len() == 2);
    sync(&host, &lib, &id, cx);
    let lanes = lanes_of(&lib, &id);
    assert_eq!(lanes[0], first);
    let row = bounds(cx, leak(format!("v3-track-{}", lanes[1])));
    assert!(bounds(cx, "v3-add-lane").origin.y + px(0.5) >= row.bottom());
}

#[gpui::test]
fn a_lanes_buttons_are_on_its_hover_card(cx: &mut TestAppContext) {
    use dr_shell::{nav::Target, pages::PageMenuHost};

    let (_dir, lib, id) = seed();
    let home = lanes_home(&lib, &id);
    let lines = lines_in(&lib, &id, &home, &["甲线", "乙线"]);
    let (first, second) = (lines[0].clone(), lines[1].clone());
    view_on(&lib, &id, &home);
    let (host, cx) = visual(cx, &lib, &id);
    open_view(&host, &lib, &id, cx);
    let ws = host.read_with(cx, |h, _| h.workspace.clone());
    let tl = host.read_with(cx, |h, _| h.timeline.clone());

    let name = leak(format!("v3-lane-row-{first}"));
    let at = bounds(cx, name).center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    frame(cx);
    assert!(
        cx.debug_bounds(leak(format!("v3-lane-actions-{first}")))
            .is_none()
    );

    let lane_rows = |lane: &str, cx: &mut VisualTestContext| -> Vec<String> {
        let extra = tl.update(cx, |t, cx| t.lane_card_rows(lane, cx));
        let target = Target::Entry {
            id: lane.parse().unwrap(),
            module: None,
        };
        cx.update(|_, cx| {
            let menu_host = PageMenuHost::of(&ws, cx);
            dr_shell::v3::card::rows(&target, &menu_host, &extra, cx)
                .into_iter()
                .map(|r| r.id.to_string())
                .collect()
        })
    };

    let first_ids = lane_rows(&first, cx);
    let remove_id = format!("v3-lane-hc-remove-{first}");
    for expected in [
        format!("v3-lane-hc-book-{first}"),
        format!("v3-lane-hc-entries-{first}"),
        format!("v3-lane-hc-down-{first}"),
        "entry-open".to_owned(),
        "entry-new".to_owned(),
        "entry-change-template".to_owned(),
        "entry-belong-to".to_owned(),
        remove_id.clone(),
        "entry-trash".to_owned(),
    ] {
        assert!(
            first_ids.iter().any(|id| id == &expected),
            "missing `{expected}` in {first_ids:?}"
        );
    }
    let remove_pos = first_ids.iter().position(|id| id == &remove_id).unwrap();
    let trash_pos = first_ids.iter().position(|id| id == "entry-trash").unwrap();
    assert!(
        remove_pos < trash_pos,
        "remove-from-view must appear before danger trash: {first_ids:?}"
    );
    assert!(
        !first_ids
            .iter()
            .any(|id| id == &format!("v3-lane-hc-up-{first}")),
        "the first lane must not expose move-up"
    );
    assert!(
        !first_ids.iter().any(|id| id == "entry-open-book"),
        "non-level storyline uses timeline lane book view without duplicating entry-open-book"
    );
    assert!(
        !first_ids
            .iter()
            .any(|id| id == &format!("v3-lane-hc-act-{first}")),
        "unexpected `act` row in {first_ids:?}"
    );

    call(
        &lib,
        "entry.set_level",
        json!({"book": id, "id": second, "level": true}),
    );
    sync(&host, &lib, &id, cx);
    let second_ids = lane_rows(&second, cx);
    assert!(
        second_ids.iter().any(|id| id == "entry-open-book"),
        "level lane must expose entry-open-book: {second_ids:?}"
    );
    assert!(
        !second_ids
            .iter()
            .any(|id| id == &format!("v3-lane-hc-book-{second}")),
        "level lane must not duplicate book view: {second_ids:?}"
    );
    assert!(
        second_ids
            .iter()
            .any(|id| id == &format!("v3-lane-hc-up-{second}")),
        "second lane exposes move-up"
    );

    let run_lane_row = |lane: &str, row_id: &str, cx: &mut VisualTestContext| {
        let extra = tl.update(cx, |t, cx| t.lane_card_rows(lane, cx));
        let target = Target::Entry {
            id: lane.parse().unwrap(),
            module: None,
        };
        cx.update(|window, cx| {
            let menu_host = PageMenuHost::of(&ws, cx);
            let row = dr_shell::v3::card::rows(&target, &menu_host, &extra, cx)
                .into_iter()
                .find(|r| r.id.as_ref() == row_id)
                .unwrap_or_else(|| panic!("row `{row_id}` not found"));
            (row.run.expect("row runnable"))(window, cx);
        });
        frame(cx);
    };

    run_lane_row(&first, &format!("v3-lane-hc-entries-{first}"), cx);
    assert!(cx.debug_bounds("v3-lane-new-entry").is_some());
    cx.simulate_mouse_move(point(px(900.), px(700.)), None, Modifiers::none());
    cx.simulate_click(point(px(900.), px(700.)), Modifiers::none());
    frame(cx);

    // Down: the two lanes change places, and so do they in the left column
    // (the lanes' order is the level's, 2026-12-04 作者定：视图绑一个层级).
    run_lane_row(&first, &format!("v3-lane-hc-down-{first}"), cx);
    wait(cx, |_| {
        lanes_of(&lib, &id) == vec![second.clone(), first.clone()]
    });
    sync(&host, &lib, &id, cx);
    assert_eq!(
        Book::load(&lib, &id).unwrap().v3().unwrap().levels[&home].children,
        vec![second.clone(), first.clone()]
    );
}

/// Opens lane `lane`'s list of entries from its hover card.
fn open_entries_of(host: &Entity<Host>, lane: &str, cx: &mut VisualTestContext) {
    use dr_shell::{nav::Target, pages::PageMenuHost};

    let (ws, tl) = host.read_with(cx, |h, _| (h.workspace.clone(), h.timeline.clone()));
    let extra = tl.update(cx, |t, cx| t.lane_card_rows(lane, cx));
    let target = Target::Entry {
        id: lane.parse().unwrap(),
        module: None,
    };
    cx.update(|window, cx| {
        let row = dr_shell::v3::card::rows(&target, &PageMenuHost::of(&ws, cx), &extra, cx)
            .into_iter()
            .find(|row| row.id.as_ref() == format!("v3-lane-hc-entries-{lane}"))
            .expect("the lane's card lists the entries");
        (row.run.expect("it opens"))(window, cx);
    });
    frame(cx);
}

/// Clicks `entry` in the open list, scrolled to.
fn pick(entry: &str, cx: &mut VisualTestContext) {
    let row = leak(format!("v3-entry-picker-{entry}"));
    let first = bounds(cx, "v3-lane-new-entry");
    // The list shows 360 of its rows at once (`popup`).
    let foot = (first.top() + px(340.)).min(px(710.));
    for _ in 0..200 {
        let at = bounds(cx, row);
        if at.center().y < foot && at.center().y > first.top() {
            cx.simulate_click(at.center(), Modifiers::none());
            frame(cx);
            return;
        }
        cx.simulate_event(ScrollEvent {
            position: first.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-40.))),
            ..Default::default()
        });
        frame(cx);
    }
    panic!("{entry} is not in the list");
}

/// 2026-12-25 作者同意：an entry already on the timeline, picked from another
/// lane's list, keeps its place and its length on every lane and is only
/// hung on that one more, in one undo step. Picked for a lane it is on,
/// nothing is written. One not on the timeline yet goes after the last card.
#[gpui::test]
fn an_entry_picked_for_another_lane_keeps_its_place(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let home = lanes_home(&lib, &id);
    let lines = lines_in(&lib, &id, &home, &["甲线", "乙线", "丙线"]);
    view_on(&lib, &id, &home);
    let shelf = root_of(&lib, &id, TPL_GROUP);
    let (card, far, new) = (
        create(&lib, &id, Some(&shelf), TPL_CHAPTER, "雨夜"),
        create(&lib, &id, Some(&shelf), TPL_CHAPTER, "码头"),
        create(&lib, &id, Some(&shelf), TPL_CHAPTER, "天亮"),
    );
    for (entry, at, span) in [(&card, 5., 3.), (&far, 40., 2.)] {
        call(
            &lib,
            "timeline_view.place",
            json!({"book": id, "view": VIEW, "entry": entry, "lane": lines[0], "at": at, "span": span}),
        );
    }
    let (host, cx) = visual(cx, &lib, &id);
    open_view(&host, &lib, &id, cx);
    let tl = host.read_with(cx, |h, _| h.timeline.clone());
    // Where `entry` stands on each of the three lanes.
    let stands = |entry: &str, cx: &mut VisualTestContext| {
        tl.read_with(cx, |t, _| t.lanes())
            .iter()
            .map(|lane| {
                let on = lane.clips.iter().find(|c| c.entry == entry);
                on.map(|c| (c.at, c.span))
            })
            .collect::<Vec<_>>()
    };
    let there = Some((5., Some(3.)));
    assert_eq!(stands(&card, cx), [there, None, None]);

    open_entries_of(&host, &lines[1], cx);
    pick(&card, cx);
    // At once, and as the library has it.
    assert_eq!(stands(&card, cx), [there, there, None]);
    wait(cx, |_| {
        call(&lib, "membership.list", json!({"book": id}))
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["member"] == json!(card) && m["host"] == json!(lines[1]))
    });
    sync(&host, &lib, &id, cx);
    assert_eq!(stands(&card, cx), [there, there, None]);

    // Again for the same lane: the list closes and nothing is written.
    let revision = |lib: &Library| Book::load(lib, &id).unwrap().v3().unwrap().revision.clone();
    let before = revision(&lib);
    open_entries_of(&host, &lines[1], cx);
    pick(&card, cx);
    assert!(cx.debug_bounds("v3-lane-new-entry").is_none());
    std::thread::sleep(Duration::from_millis(200));
    frame(cx);
    assert_eq!(revision(&lib), before);

    // So the one step there is to undo is the hanging.
    lib.undo(&Actor::User).unwrap().expect("undoable");
    sync(&host, &lib, &id, cx);
    assert_eq!(stands(&card, cx), [there, None, None]);

    open_entries_of(&host, &lines[2], cx);
    pick(&new, cx);
    assert_eq!(stands(&new, cx), [None, None, Some((43., None))]);
}

#[gpui::test]
fn removing_a_lane_from_view_hides_only_in_active_view_restores_and_undoes(
    cx: &mut TestAppContext,
) {
    use dr_shell::{nav::Target, pages::PageMenuHost};

    const OTHER_VIEW: &str = "r1213-other-view";
    let (_dir, lib, id) = seed();
    let home = lanes_home(&lib, &id);
    let lines = lines_in(&lib, &id, &home, &["甲线", "乙线"]);
    let (first, second) = (lines[0].clone(), lines[1].clone());
    view_on(&lib, &id, &home);
    call(
        &lib,
        "timeline_view.put",
        json!({"book": id, "view": {"id": OTHER_VIEW, "name": "Other view", "level": home}}),
    );
    let (host, cx) = visual(cx, &lib, &id);
    open_view(&host, &lib, &id, cx);
    let ws = host.read_with(cx, |h, _| h.workspace.clone());
    let tl = host.read_with(cx, |h, _| h.timeline.clone());

    let lanes_of_view = |view_id: &str| -> Vec<String> {
        call(&lib, "timeline_view.list", json!({"book": id}))
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["id"] == view_id)
            .unwrap()["lanes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l.as_str().unwrap().to_owned())
            .collect()
    };

    let trigger_remove_lane = |lane: &str, cx: &mut VisualTestContext| {
        let extra = tl.update(cx, |t, cx| t.lane_card_rows(lane, cx));
        let target = Target::Entry {
            id: lane.parse().unwrap(),
            module: None,
        };
        cx.update(|window, cx| {
            let menu_host = PageMenuHost::of(&ws, cx);
            let rows = dr_shell::v3::card::rows(&target, &menu_host, &extra, cx);
            let row_id = format!("v3-lane-hc-remove-{lane}");
            let remove_pos = rows.iter().position(|r| r.id.as_ref() == row_id).unwrap();
            let trash_pos = rows
                .iter()
                .position(|r| r.id.as_ref() == "entry-trash")
                .unwrap();
            assert!(remove_pos < trash_pos);
            let row = rows.into_iter().nth(remove_pos).unwrap();
            assert!(!row.danger, "remove-from-view must not be a danger action");
            (row.run.expect("remove row runnable"))(window, cx);
        });
        frame(cx);
    };

    click(cx, "v3-timeline-view-actions");
    assert!(cx.debug_bounds("v3-view-restore-hidden-lanes").is_none());
    assert!(cx.debug_bounds("v3-view-rename").is_some());
    // Esc closes the menu as a press outside it does (Y-r2c-13).
    cx.simulate_keystrokes("escape");
    frame(cx);
    assert!(cx.debug_bounds("v3-view-rename").is_none());

    trigger_remove_lane(&first, cx);
    wait(cx, |_| lanes_of_view(VIEW) == vec![second.clone()]);
    sync(&host, &lib, &id, cx);
    assert_eq!(
        lanes_of_view(OTHER_VIEW),
        vec![first.clone(), second.clone()]
    );
    let entry = call(&lib, "entry.get", json!({"book": id, "id": first}));
    assert!(entry["deleted_at"].is_null(), "entry must not be trashed");
    assert_eq!(entry["parent"], json!(home));
    assert_eq!(tl.read_with(cx, |t, _| t.hidden_lane_count()), 1);
    assert!(cx.debug_bounds(leak(format!("v3-track-{first}"))).is_none());
    assert!(cx.debug_bounds("v3-empty-restore-hidden-lanes").is_none());

    lib.undo(&Actor::User).unwrap().expect("undoable");
    sync(&host, &lib, &id, cx);
    assert_eq!(lanes_of_view(VIEW), vec![first.clone(), second.clone()]);
    assert_eq!(tl.read_with(cx, |t, _| t.hidden_lane_count()), 0);

    trigger_remove_lane(&first, cx);
    wait(cx, |_| lanes_of_view(VIEW) == vec![second.clone()]);
    sync(&host, &lib, &id, cx);
    click(cx, "v3-timeline-view-actions");
    assert!(
        cx.debug_bounds("v3-view-restore-hidden-lanes").is_some(),
        "ViewActions menu must expose restore-hidden-lanes when lanes are hidden"
    );
    click(cx, "v3-view-restore-hidden-lanes");
    wait(cx, |_| {
        lanes_of_view(VIEW) == vec![first.clone(), second.clone()]
    });
    sync(&host, &lib, &id, cx);
    assert_eq!(tl.read_with(cx, |t, _| t.hidden_lane_count()), 0);

    trigger_remove_lane(&first, cx);
    wait(cx, |_| lanes_of_view(VIEW) == vec![second.clone()]);
    sync(&host, &lib, &id, cx);
    trigger_remove_lane(&second, cx);
    wait(cx, |_| lanes_of_view(VIEW).is_empty());
    sync(&host, &lib, &id, cx);
    assert_eq!(tl.read_with(cx, |t, _| t.hidden_lane_count()), 2);
    assert!(
        cx.debug_bounds("v3-empty-restore-hidden-lanes").is_some(),
        "empty view with hidden lanes must offer an inline restore button"
    );
    click(cx, "v3-empty-restore-hidden-lanes");
    wait(cx, |_| {
        lanes_of_view(VIEW) == vec![first.clone(), second.clone()]
    });
    sync(&host, &lib, &id, cx);
    assert_eq!(tl.read_with(cx, |t, _| t.hidden_lane_count()), 0);
    assert!(cx.debug_bounds("v3-empty-restore-hidden-lanes").is_none());

    lib.undo(&Actor::User).unwrap().expect("undoable");
    sync(&host, &lib, &id, cx);
    assert!(lanes_of_view(VIEW).is_empty());
    assert_eq!(tl.read_with(cx, |t, _| t.hidden_lane_count()), 2);
    lib.redo(&Actor::User).unwrap().expect("redoable");
    sync(&host, &lib, &id, cx);
    assert_eq!(lanes_of_view(VIEW), vec![first.clone(), second.clone()]);
    assert_eq!(tl.read_with(cx, |t, _| t.hidden_lane_count()), 0);
}

#[gpui::test]
fn a_clips_hover_card_exposes_sidebar_rows_and_remove_from_lane(cx: &mut TestAppContext) {
    use dr_shell::{nav::Target, pages::PageMenuHost};

    let (_dir, lib, id) = seed();
    let home = lanes_home(&lib, &id);
    let manuscript = root_of(&lib, &id, "tpl-manuscript");
    let line = create(&lib, &id, Some(&home), TPL_STORYLINE, "甲线");
    let chapter = create(&lib, &id, Some(&manuscript), TPL_CHAPTER, "第一章");
    view_on(&lib, &id, &home);
    call(
        &lib,
        "membership.add",
        json!({"book": id, "host": line, "member": chapter}),
    );
    let (host, cx) = visual(cx, &lib, &id);
    open_view(&host, &lib, &id, cx);
    let ws = host.read_with(cx, |h, _| h.workspace.clone());
    let tl = host.read_with(cx, |h, _| h.timeline.clone());

    let extra = tl.update(cx, |t, cx| t.clip_card_rows(&line, &chapter, cx));
    let target = Target::Entry {
        id: chapter.parse().unwrap(),
        module: None,
    };
    let rows = cx.update(|_, cx| {
        let menu_host = PageMenuHost::of(&ws, cx);
        dr_shell::v3::card::rows(&target, &menu_host, &extra, cx)
    });
    let ids: Vec<String> = rows.iter().map(|r| r.id.to_string()).collect();
    let rm_id = format!("v3-clip-hc-rm-{chapter}");
    for expected in [
        "entry-open",
        "entry-new",
        "entry-change-template",
        "entry-belong-to",
        rm_id.as_str(),
        "entry-trash",
    ] {
        assert!(
            ids.iter().any(|r| r == expected),
            "missing `{expected}` in clip card rows: {ids:?}"
        );
    }
    let rm_pos = ids.iter().position(|r| r == &rm_id).unwrap();
    let trash_pos = ids.iter().position(|r| r == "entry-trash").unwrap();
    assert!(
        rm_pos < trash_pos,
        "remove-from-lane must appear before danger trash: {ids:?}"
    );

    cx.update(|window, cx| {
        let row = rows.into_iter().find(|r| r.id.as_ref() == rm_id).unwrap();
        (row.run.expect("remove runnable"))(window, cx);
    });
    wait(cx, |_| {
        Book::load(&lib, &id)
            .unwrap()
            .v3()
            .unwrap()
            .memberships
            .iter()
            .all(|m| !(m.host == line && m.member == chapter))
    });
}

#[gpui::test]
fn pin_vertical_guide_lines_run_through_lanes_and_empty_space_below(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let home = lanes_home(&lib, &id);
    let lines = lines_in(&lib, &id, &home, &["甲线", "乙线"]);
    view_on(&lib, &id, &home);
    call(
        &lib,
        "timeline_view.put_pin",
        json!({
            "book": id,
            "view": VIEW,
            "pin": {
                "id": "pin-accent-fallback",
                "at": 5.0,
                "label": "第一幕",
                "color": null
            }
        }),
    );
    let (host, cx) = visual(cx, &lib, &id);
    open_view(&host, &lib, &id, cx);

    let lane0_guide = bounds(
        cx,
        leak(format!("v3-pin-guide-{}-pin-accent-fallback", lines[0])),
    );
    let lane1_guide = bounds(
        cx,
        leak(format!("v3-pin-guide-{}-pin-accent-fallback", lines[1])),
    );
    let empty_guide = bounds(cx, "v3-empty-pin-guide-pin-accent-fallback");
    let empty_box = bounds(cx, "v3-empty-lanes-drop");

    assert!(
        (lane0_guide.left() - lane1_guide.left()).abs() < px(0.5),
        "lane pin guides must align vertically: {lane0_guide:?} vs {lane1_guide:?}"
    );
    assert!(
        (lane0_guide.left() - empty_guide.left()).abs() < px(0.5),
        "empty-space pin guide must align with lane guides: {lane0_guide:?} vs {empty_guide:?}"
    );
    assert!(
        (empty_guide.top() - empty_box.top()).abs() < px(0.5)
            && (empty_guide.bottom() - empty_box.bottom()).abs() < px(0.5),
        "empty-space pin guide spans the full empty drop area: {empty_guide:?} vs {empty_box:?}"
    );
}

/// 「lane 的白底宽度还是很窄」: the paper was as wide as the scale out to
/// its last card, at least 800 px, so a wider panel showed its end. Now it
/// reaches a screen past the last card and twice the panel's width at
/// least, following the panel as it widens.
#[gpui::test]
fn the_lanes_paper_reaches_past_the_panel_and_a_screen_past_the_last_card(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let home = lanes_home(&lib, &id);
    let manuscript = root_of(&lib, &id, "tpl-manuscript");
    let line = create(&lib, &id, Some(&home), TPL_STORYLINE, "甲线");
    let chapter = create(&lib, &id, Some(&manuscript), TPL_CHAPTER, "第一章");
    view_on(&lib, &id, &home);
    call(
        &lib,
        "membership.add",
        json!({"book": id, "host": line, "member": chapter}),
    );
    let (host, cx) = visual(cx, &lib, &id);
    open_view(&host, &lib, &id, cx);
    let track = leak(format!("v3-track-{line}"));
    // The tracks' width on screen: the window's (the timeline fills it)
    // less the name column's.
    let visible = |cx: &mut VisualTestContext| {
        let window = cx.update(|w, _| w.viewport_size().width);
        window - bounds(cx, "v3-lane-rail").right()
    };

    let tracks_w = visible(cx);
    let paper = bounds(cx, track);
    assert!(paper.size.width + px(0.5) >= tracks_w * 2.0, "{paper:?}");
    assert!(paper.right() >= bounds(cx, "v3-lane-rail").right() + tracks_w);

    // A wider panel: the paper follows.
    cx.simulate_resize(size(px(2200.0), px(720.0)));
    frame(cx);
    frame(cx);
    let tracks_w = visible(cx);
    assert!(tracks_w > px(2000.0));
    assert!(bounds(cx, track).size.width + px(0.5) >= tracks_w * 2.0);

    // A card far to the right: a screen of paper past it.
    call(
        &lib,
        "timeline_view.place",
        json!({"book": id, "view": VIEW, "entry": chapter, "at": 900.0}),
    );
    sync(&host, &lib, &id, cx);
    let t = host.read_with(cx, |h, _| h.timeline.clone());
    let unit = t.read_with(cx, |t, _| t.scale().unit());
    let card_end = (900.0 + model::DEFAULT_SPAN) as f32 * unit;
    assert!(
        bounds(cx, track).size.width + px(0.5) >= px(card_end) + tracks_w,
        "{:?} for a card ending {card_end} px in",
        bounds(cx, track)
    );
}

/// 「拖动时……只保留这个 indicator」: a card dragged in its lanes shows its
/// own slab moving in them and nothing under the hand; taken out of the
/// timeline (towards the left column) the ghost shows, and back over the
/// lanes it goes again. The drop still moves the card to the other lane.
#[gpui::test]
fn a_card_dragged_in_the_lanes_shows_only_its_slab(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let home = lanes_home(&lib, &id);
    let manuscript = root_of(&lib, &id, "tpl-manuscript");
    let lines = lines_in(&lib, &id, &home, &["甲线", "乙线"]);
    let (first, second) = (lines[0].clone(), lines[1].clone());
    let chapter = create(&lib, &id, Some(&manuscript), TPL_CHAPTER, "第一章");
    view_on(&lib, &id, &home);
    call(
        &lib,
        "membership.add",
        json!({"book": id, "host": first, "member": chapter}),
    );
    let (host, cx) = visual(cx, &lib, &id);
    open_view(&host, &lib, &id, cx);
    let clip = leak(format!("v3-clip-{first}-{chapter}"));
    wait(cx, |cx| cx.debug_bounds(clip).is_some());

    let from = bounds(cx, clip);
    let from = point(from.origin.x + px(10.), from.center().y);
    let other = bounds(cx, leak(format!("v3-track-{second}")));
    let over_other = point(other.origin.x + px(240.), other.center().y);
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        from + point(px(8.), px(0.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    frame(cx);
    cx.simulate_mouse_move(over_other, MouseButton::Left, Modifiers::none());
    frame(cx);
    assert!(cx.debug_bounds("v3-drag-slab").is_some(), "the slab moves");
    assert!(
        cx.debug_bounds("v3-drag-ghost").is_none(),
        "nothing under the hand"
    );

    // Out over the header (above the lanes, outside them): the ghost shows.
    let header = point(px(400.), bounds(cx, "v3-lane-rail").origin.y - px(10.));
    cx.simulate_mouse_move(header, MouseButton::Left, Modifiers::none());
    frame(cx);
    assert!(cx.debug_bounds("v3-drag-ghost").is_some());

    cx.simulate_mouse_move(over_other, MouseButton::Left, Modifiers::none());
    frame(cx);
    assert!(cx.debug_bounds("v3-drag-ghost").is_none());
    cx.simulate_mouse_up(over_other, MouseButton::Left, Modifiers::none());
    frame(cx);
    wait(cx, |_| {
        call(&lib, "membership.list", json!({"book": id}))
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["member"] == chapter)
            .map(|m| m["host"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
            == vec![second.clone()]
    });
}

/// 「底栏别叫故事线时间线了，就叫底栏就行」: the bottom panel's toggle, its
/// tooltip and screen-reader name, says bottom panel in every language.
#[test]
fn the_bottom_panel_is_not_called_the_storyline_timeline() {
    let own = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../dr-i18n/own");
    let mut languages = 0;
    for entry in std::fs::read_dir(&own).unwrap() {
        let path = entry.unwrap().path();
        let raw = std::fs::read_to_string(&path).unwrap();
        for old in [
            "故事线时间线",
            "故事線時間線",
            "Storyline Timeline",
            "ストーリーラインのタイムライン",
            "스토리라인 타임라인",
        ] {
            assert!(!raw.contains(old), "{path:?} still says {old}");
        }
        let v: Value = serde_json::from_str(&raw).unwrap();
        for key in ["collapseTimeline", "expandTimeline"] {
            assert!(v["v3Shell"][key].is_string(), "{path:?} {key}");
        }
        languages += 1;
    }
    assert_eq!(languages, 9);
    let zh: Value =
        serde_json::from_str(&std::fs::read_to_string(own.join("zh-CN.json")).unwrap()).unwrap();
    assert_eq!(zh["v3Shell"]["collapseTimeline"], "收起底栏");
    assert_eq!(zh["v3Shell"]["expandTimeline"], "展开底栏");
}

/// The lanes' window on screen: under the ruler, down to the panel's
/// bottom (the name column is as tall as the panel's body).
fn lanes_window(cx: &mut VisualTestContext) -> (Pixels, Pixels) {
    let rail = bounds(cx, "v3-lane-rail");
    (rail.origin.y + px(model::RULER), rail.bottom())
}

/// Where the lane `lane` stands now: its track's top and its name's.
fn lane_tops(cx: &mut VisualTestContext, lane: &str) -> (Pixels, Pixels) {
    (
        bounds(cx, leak(format!("v3-track-{lane}"))).origin.y,
        bounds(cx, leak(format!("v3-lane-row-{lane}"))).origin.y,
    )
}

/// The lane's name moved as far as its track (`lane_tops` before, after).
fn went_together(from: (Pixels, Pixels), to: (Pixels, Pixels)) {
    let (track, name) = (from.0 - to.0, from.1 - to.1);
    assert!(
        (track - name).abs() < px(0.5),
        "the track went {track:?}, the name {name:?}"
    );
}

/// The drag moves to `to`, `times` times over (each move a frame).
fn drag_over(cx: &mut VisualTestContext, to: gpui::Point<Pixels>, times: usize) {
    for _ in 0..times {
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
        frame(cx);
    }
}

/// Starts dragging what the host's drag source holds.
fn pick_up(cx: &mut VisualTestContext) -> gpui::Point<Pixels> {
    let source = bounds(cx, "r1203-drag-source").center();
    cx.simulate_mouse_down(source, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        source + point(px(8.), px(0.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    frame(cx);
    source
}

/// 「底栏默认只有 180 高，泳道改 48 后两条就满了」(2026-12-03, the
/// author took 乙): an entry dragged from the left column near the lanes'
/// bottom scrolls them down a step on each move, the name column with
/// them, until the room under the last lane shows, and no further; in the
/// middle nothing scrolls; near their top they scroll back up, to where
/// they started and no further. The room that scrolled into sight takes
/// the drop.
#[gpui::test]
fn a_drag_near_the_lanes_bottom_scrolls_them_down_to_the_room_under_the_last(
    cx: &mut TestAppContext,
) {
    let (_dir, lib, id) = seed();
    let home = lanes_home(&lib, &id);
    let manuscript = root_of(&lib, &id, "tpl-manuscript");
    let lines = lines_in(&lib, &id, &home, &["甲线", "乙线", "丙线", "丁线"]);
    let chapter = create(&lib, &id, Some(&manuscript), TPL_CHAPTER, "第一章");
    view_on(&lib, &id, &home);
    let (host, cx) = visual(cx, &lib, &id);
    open_view(&host, &lib, &id, cx);
    // The bar at its first height (180), under the host's drag source.
    let drag = EntryDrag::new(page(&host, &lib, &id, cx), &chapter, "第一章");
    host.update(cx, |h, cx| {
        h.drag = Some(drag);
        cx.notify();
    });
    cx.simulate_resize(size(px(1280.0), px(30.0 + 180.0)));
    frame(cx);
    frame(cx);
    let (top, bottom) = lanes_window(cx);
    assert!(((bottom - top) - px(180.0 - model::HEAD - model::RULER)).abs() < px(0.5));
    let first = lines[0].as_str();
    let start = lane_tops(cx, first);
    let room = bounds(cx, "v3-empty-lanes-drop");
    assert!(room.origin.y > bottom, "the room is out of sight: {room:?}");

    let source = pick_up(cx);
    let x = bounds(cx, "v3-lane-rail").right() + px(300.);

    // In the middle: nothing scrolls.
    drag_over(cx, point(x, (top + bottom) / 2.0), 6);
    assert_eq!(lane_tops(cx, first), start);

    // Near the bottom: down, the names with the lanes.
    drag_over(cx, point(x, bottom - px(6.)), 3);
    let (track, name) = lane_tops(cx, first);
    assert!(track < start.0, "{track:?} from {:?}", start.0);
    went_together(start, (track, name));

    // On to the end: the room under the last lane in sight, and no further.
    drag_over(cx, point(x, bottom - px(6.)), 40);
    let end = lane_tops(cx, first);
    let room = bounds(cx, "v3-empty-lanes-drop");
    assert!(
        (room.bottom() - bottom).abs() < px(1.0),
        "{room:?} ends at the lanes' bottom {bottom:?}"
    );
    assert!(room.origin.y + px(model::ROW) <= bottom + px(1.0));
    drag_over(cx, point(x, bottom - px(1.)), 5);
    assert_eq!(lane_tops(cx, first), end, "stops at the end");
    went_together(start, end);

    // The last lane, now in sight, takes the drop; the room itself takes
    // nothing (2026-12-04 作者定：视图绑一个层级).
    let last = bounds(cx, leak(format!("v3-track-{}", lines[3])));
    let at = point(x, last.center().y);
    assert!(at.y > top && at.y < bottom);
    drag_over(cx, at, 1);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    frame(cx);
    wait(cx, |_| {
        call(&lib, "membership.list", json!({"book": id}))
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["member"] == chapter && m["host"] == json!(lines[3]))
    });
    assert_eq!(lanes_of(&lib, &id), lines);
    sync(&host, &lib, &id, cx);

    // Near the top: back up, to where it started and no further.
    let drag = EntryDrag::new(page(&host, &lib, &id, cx), &lines[1], "乙线");
    host.update(cx, |h, cx| {
        h.drag = Some(drag);
        cx.notify();
    });
    frame(cx);
    let (top, bottom) = lanes_window(cx);
    let low = lane_tops(cx, first);
    assert!(low.0 < start.0, "still scrolled: {low:?}");
    assert_eq!(pick_up(cx), source);
    drag_over(cx, point(x, (top + bottom) / 2.0), 3);
    assert_eq!(lane_tops(cx, first), low);
    drag_over(cx, point(x, top + px(6.)), 3);
    let up = lane_tops(cx, first);
    assert!(up.0 > low.0, "{up:?} from {low:?}");
    drag_over(cx, point(x, top + px(6.)), 40);
    assert_eq!(lane_tops(cx, first), start, "back where it started");
    drag_over(cx, point(x, top - px(4.)), 5);
    assert_eq!(lane_tops(cx, first), start, "not past the top");
    // Let go over the drag source, outside the panel: nothing changes.
    cx.simulate_mouse_up(source, MouseButton::Left, Modifiers::none());
    frame(cx);
    assert_eq!(lanes_of(&lib, &id), lines);
}

/// Filled (lanes 76 high), a card dragged in its lanes near their bottom
/// scrolls them down as well, and lets go on a lane that was out of sight.
#[gpui::test]
fn filled_a_card_dragged_near_the_lanes_bottom_scrolls_them_too(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let home = lanes_home(&lib, &id);
    let manuscript = root_of(&lib, &id, "tpl-manuscript");
    let lines = lines_in(&lib, &id, &home, &["甲线", "乙线", "丙线", "丁线"]);
    let chapter = create(&lib, &id, Some(&manuscript), TPL_CHAPTER, "第一章");
    view_on(&lib, &id, &home);
    call(
        &lib,
        "membership.add",
        json!({"book": id, "host": lines[0], "member": chapter}),
    );
    let (host, cx) = visual(cx, &lib, &id);
    open_view(&host, &lib, &id, cx);
    let ws = host.read_with(cx, |h, _| h.workspace.clone());
    ws.update(cx, |ws, cx| {
        // Reduced motion: filled at once.
        assert!(ws.enter_fill_with_motion(FillPlace::Bottom, true, cx));
    });
    cx.simulate_resize(size(px(1280.0), px(300.0)));
    frame(cx);
    frame(cx);
    let first = lines[0].as_str();
    let last = leak(format!("v3-track-{}", lines[3]));
    assert_eq!(
        bounds(cx, leak(format!("v3-track-{first}"))).size.height,
        px(model::FILLED_ROW)
    );
    let (top, bottom) = lanes_window(cx);
    assert!(
        bounds(cx, last).center().y > bottom,
        "the last lane is below"
    );
    let clip = leak(format!("v3-clip-{first}-{chapter}"));
    wait(cx, |cx| cx.debug_bounds(clip).is_some());

    let from = bounds(cx, clip);
    let from = point(from.origin.x + px(10.), from.center().y);
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        from + point(px(8.), px(0.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    frame(cx);
    let start = lane_tops(cx, first);
    let x = px(600.);
    drag_over(cx, point(x, (top + bottom) / 2.0), 4);
    assert_eq!(lane_tops(cx, first), start);
    drag_over(cx, point(x, bottom - px(4.)), 40);
    let end = lane_tops(cx, first);
    assert!(end.0 < start.0, "{end:?} from {start:?}");
    went_together(start, end);
    let room = bounds(cx, "v3-empty-lanes-drop");
    assert!((room.bottom() - bottom).abs() < px(1.0), "{room:?}");

    // Over the last lane, now in sight: let go there.
    let over = point(x, bounds(cx, last).center().y);
    assert!(over.y > top && over.y < bottom);
    drag_over(cx, over, 1);
    cx.simulate_mouse_up(over, MouseButton::Left, Modifiers::none());
    frame(cx);
    wait(cx, |_| {
        call(&lib, "membership.list", json!({"book": id}))
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["member"] == chapter)
            .map(|m| m["host"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
            == vec![lines[3].clone()]
    });
}

/// A wheel event at `at` with `delta` px (a trackpad's), then a frame.
fn wheel(
    cx: &mut VisualTestContext,
    at: gpui::Point<Pixels>,
    delta: (f32, f32),
    phase: TouchPhase,
    modifiers: Modifiers,
) {
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(delta.0), px(delta.1))),
        modifiers,
        touch_phase: phase,
        source: ScrollSource::Pointer,
    });
    frame(cx);
}

/// A mouse wheel's turn at `at`, `lines` each way (no touch phases).
fn wheel_lines(
    cx: &mut VisualTestContext,
    at: gpui::Point<Pixels>,
    lines: (f32, f32),
    modifiers: Modifiers,
) {
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Lines(point(lines.0, lines.1)),
        modifiers,
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    });
    frame(cx);
}

/// Where the lanes stand: how far the first lane's track starts from the
/// left (it moves left as the tracks scroll sideways), and its track's
/// and name's tops (they move up as the lanes scroll down).
fn lanes_at(cx: &mut VisualTestContext, lane: &str) -> (Pixels, (Pixels, Pixels)) {
    (
        bounds(cx, leak(format!("v3-track-{lane}"))).origin.x,
        lane_tops(cx, lane),
    )
}

/// Four lanes in a view, the timeline in the bar at its first height
/// (180): the lanes scroll up and down (two show), the tracks sideways
/// (the paper is two screens wide at least).
fn four_lanes_in_the_bar(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    Entity<Host>,
    Vec<String>,
    &mut VisualTestContext,
) {
    let (dir, lib, id) = seed();
    let home = lanes_home(&lib, &id);
    let lines = lines_in(&lib, &id, &home, &["甲线", "乙线", "丙线", "丁线"]);
    view_on(&lib, &id, &home);
    let (host, cx) = visual(cx, &lib, &id);
    open_view(&host, &lib, &id, cx);
    cx.simulate_resize(size(px(1280.0), px(180.0)));
    frame(cx);
    frame(cx);
    (dir, host, lines, cx)
}

/// Free 2D trackpad panning across both tracks (X) and lanes + rail (Y),
/// matching the relations force graph and the header 2D minimap. Pure vertical
/// or horizontal mouse wheel inputs still move only their own axis, ⌘+wheel
/// zooms without scrolling, and no wheel event bleeds out to outer panes.
#[gpui::test]
fn the_wheel_pans_the_bottom_panel_freely_in_2d(cx: &mut TestAppContext) {
    let (_dir, host, lines, cx) = four_lanes_in_the_bar(cx);
    let first = lines[0].as_str();
    let (top, bottom) = lanes_window(cx);
    let x = bounds(cx, "v3-lane-rail").right() + px(300.);
    let over_lanes = point(x, (top + bottom) / 2.0);
    let start = lanes_at(cx, first);

    // A diagonal, curving two-finger gesture moves both tracks and lanes
    // smoothly together without locking to the initial axis.
    let none = Modifiers::none();
    wheel(cx, over_lanes, (-20., -10.), TouchPhase::Started, none);
    wheel(cx, over_lanes, (-30., -15.), TouchPhase::Moved, none);
    wheel(cx, over_lanes, (10., 5.), TouchPhase::Moved, none);
    wheel(cx, over_lanes, (0., 0.), TouchPhase::Ended, none);
    let curved = lanes_at(cx, first);
    assert!(
        ((start.0 - curved.0) - px(40.)).abs() < px(0.5),
        "tracks panned 40 px horizontally: {curved:?} from {start:?}"
    );
    assert!(
        ((start.1.0 - curved.1.0) - px(20.)).abs() < px(0.5),
        "lanes panned 20 px vertically: {curved:?} from {start:?}"
    );
    went_together(start.1, curved.1);

    // Pure mouse wheel vertical moves only lanes; Shift+wheel moves only tracks.
    wheel_lines(cx, over_lanes, (0., -1.), none);
    let turned = lanes_at(cx, first);
    assert_eq!(
        turned.0, curved.0,
        "pure vertical wheel never drifts sideways"
    );
    assert!(turned.1.0 < curved.1.0, "{turned:?} from {curved:?}");
    wheel_lines(cx, over_lanes, (-1., 0.), Modifiers::shift());
    let shifted = lanes_at(cx, first);
    assert_eq!(shifted.1, turned.1, "pure horizontal wheel keeps lanes put");
    assert!(shifted.0 < turned.0, "{shifted:?} from {turned:?}");
    wheel_lines(cx, over_lanes, (0., -1.), none);
    let again = lanes_at(cx, first);
    assert_eq!(again.0, shifted.0);
    assert!(again.1.0 < shifted.1.0, "{again:?} from {shifted:?}");

    // ⌘ and the wheel over the tracks: zoomed, nothing scrolled.
    let t = host.read_with(cx, |h, _| h.timeline.clone());
    wheel(
        cx,
        over_lanes,
        (0., -40.),
        TouchPhase::Started,
        Modifiers::command(),
    );
    assert!(t.read_with(cx, |t, _| t.zoom()) < 1.0);
    assert_eq!(lanes_at(cx, first).1, again.1);

    // Over the lane names: both horizontal and vertical deltas pan cleanly.
    let names = bounds(cx, "v3-lane-rail");
    let over_names = point(names.center().x, (top + bottom) / 2.0);
    let before = lanes_at(cx, first);
    wheel(cx, over_names, (-40., 10.), TouchPhase::Started, none);
    let panned_names = lanes_at(cx, first);
    assert!(
        ((before.0 - panned_names.0) - px(40.)).abs() < px(0.5),
        "tracks went 40 px sideways over names: {panned_names:?} from {before:?}"
    );
    assert!(
        ((panned_names.1.0 - before.1.0) - px(10.)).abs() < px(0.5),
        "lanes went 10 px up over names: {panned_names:?} from {before:?}"
    );
    went_together(before.1, panned_names.1);

    // Over the ruler: both horizontal and vertical deltas pan cleanly.
    let over_ruler = point(x, top - px(model::RULER / 2.0));
    wheel(cx, over_ruler, (-20., -20.), TouchPhase::Started, none);
    let ruled = lanes_at(cx, first);
    assert!(
        ((panned_names.0 - ruled.0) - px(20.)).abs() < px(0.5),
        "tracks went 20 px sideways over ruler: {ruled:?} from {panned_names:?}"
    );
    assert!(
        ((panned_names.1.0 - ruled.1.0) - px(20.)).abs() < px(0.5),
        "lanes went 20 px down over ruler: {ruled:?} from {panned_names:?}"
    );
    went_together(panned_names.1, ruled.1);
    assert_eq!(
        host.read_with(cx, |h, _| h.leaked_scrolls.get()),
        0,
        "timeline wheel events never bleed out to outer scroll containers"
    );
}

/// Filled (lanes 76 high) pans freely in 2D across both axes as well.
#[gpui::test]
fn filled_the_wheel_pans_freely_in_2d_too(cx: &mut TestAppContext) {
    let (_dir, host, lines, cx) = four_lanes_in_the_bar(cx);
    let ws = host.read_with(cx, |h, _| h.workspace.clone());
    ws.update(cx, |ws, cx| {
        // Reduced motion: filled at once.
        assert!(ws.enter_fill_with_motion(FillPlace::Bottom, true, cx));
    });
    cx.simulate_resize(size(px(1280.0), px(300.0)));
    frame(cx);
    frame(cx);
    let first = lines[0].as_str();
    assert_eq!(
        bounds(cx, leak(format!("v3-track-{first}"))).size.height,
        px(model::FILLED_ROW)
    );
    let (top, bottom) = lanes_window(cx);
    let over_lanes = point(px(600.), (top + bottom) / 2.0);
    let none = Modifiers::none();
    let start = lanes_at(cx, first);
    wheel(cx, over_lanes, (-25., -10.), TouchPhase::Started, none);
    wheel(cx, over_lanes, (-15., -20.), TouchPhase::Moved, none);
    let panned = lanes_at(cx, first);
    assert!(
        ((start.0 - panned.0) - px(40.)).abs() < px(0.5),
        "tracks panned 40 px sideways: {panned:?}"
    );
    assert!(
        ((start.1.0 - panned.1.0) - px(30.)).abs() < px(0.5),
        "lanes panned 30 px down: {panned:?}"
    );
    went_together(start.1, panned.1);
}

/// Header minimap sits between left view actions and right toolbar buttons,
/// tracks horizontal and vertical lane scrolling in 2D, and pans both axes
/// (keeping the lane-name rail synchronized) on click and drag.
#[gpui::test]
fn header_minimap_tracks_2d_scroll_and_drags_lanes_in_both_axes(cx: &mut TestAppContext) {
    let (_dir, host, lines, cx) = four_lanes_in_the_bar(cx);
    frame(cx);
    let t = host.read_with(cx, |h, _| h.timeline.clone());
    let first = lines[0].as_str();

    let header_b = bounds(cx, "v3-timeline-header");
    let new_b = bounds(cx, "v3-timeline-new");
    let map_b = bounds(cx, "v3-timeline-minimap");
    assert!(
        map_b.left() >= new_b.right() - px(1.0) && map_b.right() <= header_b.right(),
        "minimap sits inside the header right of the new-view button: new={new_b:?} map={map_b:?} header={header_b:?}"
    );
    assert!(
        map_b.left() - new_b.right() <= px(16.0),
        "minimap starts right next to left controls without wasted centering margin: new={new_b:?} map={map_b:?}"
    );
    assert!(
        map_b.size.width > px(800.0) && map_b.size.height >= px(24.0),
        "minimap fills the middle blank area adaptively instead of capping narrow: {map_b:?}"
    );

    // Resizing the window expands and shrinks the minimap width to keep filling the middle.
    cx.simulate_resize(size(px(900.0), px(180.0)));
    frame(cx);
    let narrow_map_b = bounds(cx, "v3-timeline-minimap");
    assert!(
        narrow_map_b.size.width < map_b.size.width - px(250.0),
        "minimap shrinks with narrower header: narrow={narrow_map_b:?} base={map_b:?}"
    );
    cx.simulate_resize(size(px(1280.0), px(180.0)));
    frame(cx);
    frame(cx);
    let map_b = bounds(cx, "v3-timeline-minimap");

    let inner_w = f32::from(map_b.size.width) - 2.0 * dr_view_timeline::v3::minimap::MINIMAP_INSET;
    let inner_h = f32::from(map_b.size.height) - 2.0 * dr_view_timeline::v3::minimap::MINIMAP_INSET;

    let vp0 = t.read_with(cx, |t, _| {
        t.current_minimap_metrics()
            .unwrap()
            .viewport_rect(inner_w, inner_h)
    });
    assert!(
        vp0.x.abs() < 0.5 && vp0.y.abs() < 0.5,
        "starts at origin: {vp0:?}"
    );
    assert!(
        vp0.w < inner_w && vp0.h < inner_h,
        "both axes scrollable: {vp0:?}"
    );

    // Scroll tracks sideways -> floating viewport box moves right only.
    let (top, bottom) = lanes_window(cx);
    let over_lanes = point(
        bounds(cx, "v3-lane-rail").right() + px(300.0),
        (top + bottom) / 2.0,
    );
    wheel(
        cx,
        over_lanes,
        (-200.0, 0.0),
        TouchPhase::Started,
        Modifiers::none(),
    );
    let vp_h = t.read_with(cx, |t, _| {
        t.current_minimap_metrics()
            .unwrap()
            .viewport_rect(inner_w, inner_h)
    });
    assert!(
        vp_h.x > vp0.x + 1.0,
        "viewport frame moved right: {vp_h:?} vs {vp0:?}"
    );
    assert!(
        (vp_h.y - vp0.y).abs() < 0.5,
        "vertical frame stayed put: {vp_h:?}"
    );

    // Scroll lanes down -> floating viewport box moves down only.
    wheel(
        cx,
        over_lanes,
        (0.0, -50.0),
        TouchPhase::Started,
        Modifiers::none(),
    );
    let vp_hv = t.read_with(cx, |t, _| {
        t.current_minimap_metrics()
            .unwrap()
            .viewport_rect(inner_w, inner_h)
    });
    assert!(
        (vp_hv.x - vp_h.x).abs() < 0.5,
        "horizontal frame stayed put: {vp_hv:?}"
    );
    assert!(
        vp_hv.y > vp_h.y + 1.0,
        "viewport frame moved down: {vp_hv:?} vs {vp_h:?}"
    );

    // Click and drag inside the minimap toward its bottom-right pans both axes together.
    let before_drag = lanes_at(cx, first);
    let start_pt = point(
        map_b.left() + map_b.size.width * 0.65,
        map_b.top() + map_b.size.height * 0.65,
    );
    let end_pt = point(
        map_b.left() + map_b.size.width * 0.85,
        map_b.top() + map_b.size.height * 0.90,
    );
    cx.simulate_mouse_down(start_pt, MouseButton::Left, Modifiers::none());
    frame(cx);
    cx.simulate_mouse_move(end_pt, Some(MouseButton::Left), Modifiers::none());
    frame(cx);
    cx.simulate_mouse_up(end_pt, MouseButton::Left, Modifiers::none());
    frame(cx);

    let after_drag = lanes_at(cx, first);
    assert!(
        after_drag.0 < before_drag.0 - px(10.0),
        "dragging minimap right scrolled tracks right: {after_drag:?} vs {before_drag:?}"
    );
    assert!(
        after_drag.1.0 < before_drag.1.0 - px(5.0),
        "dragging minimap down scrolled lanes down: {after_drag:?} vs {before_drag:?}"
    );
    went_together(before_drag.1, after_drag.1);

    // Clicking near top-left jumps both axes back to the start.
    let home_pt = point(map_b.left() + px(4.0), map_b.top() + px(3.0));
    cx.simulate_mouse_down(home_pt, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(home_pt, MouseButton::Left, Modifiers::none());
    frame(cx);
    let m_home = t.read_with(cx, |t, _| t.current_minimap_metrics().unwrap());
    assert!(
        m_home.scroll_x < 1.0 && m_home.scroll_y < 1.0,
        "returned to origin: {m_home:?}"
    );

    // Minimap show/hide toggle sits immediately to the left of the read-through view button.
    let toggle_b = bounds(cx, "v3-timeline-minimap-toggle");
    let book_b = bounds(cx, "v3-view-open-book");
    assert!(
        toggle_b.right() <= book_b.left() + px(1.0)
            && (f32::from(toggle_b.center().y) - f32::from(book_b.center().y)).abs() < 4.0,
        "minimap toggle must sit directly left of read-through view: toggle={toggle_b:?} book={book_b:?}"
    );
    assert!(t.read_with(cx, |t, _| t.show_minimap()));

    // Clicking the toggle hides the minimap; clicking again restores it.
    cx.simulate_click(toggle_b.center(), Modifiers::none());
    frame(cx);
    assert!(!t.read_with(cx, |t, _| t.show_minimap()));
    assert!(
        cx.debug_bounds("v3-timeline-minimap").is_none(),
        "minimap disappears when toggled off"
    );
    let toggle_center = bounds(cx, "v3-timeline-minimap-toggle").center();
    cx.simulate_click(toggle_center, Modifiers::none());
    frame(cx);
    assert!(t.read_with(cx, |t, _| t.show_minimap()));
    assert!(
        cx.debug_bounds("v3-timeline-minimap").is_some(),
        "minimap reappears when toggled back on"
    );
}

/// The panel's top edge lies over the first pixels of the header minimap
/// (author, 2026-12-23: 「用鼠标拖拽底栏顶部调节高度时，容易误触小地图跳转lanes
/// 位置。」). A press anywhere on that edge is the edge's alone: it drags the
/// height and the lanes stay where they were. Before, the minimap took the
/// press too and then the whole drag, so the panel stayed and the lanes
/// jumped. Just under the edge the minimap answers as it did.
#[gpui::test]
fn the_panels_top_edge_over_the_minimap_drags_the_height_and_not_the_lanes(
    cx: &mut TestAppContext,
) {
    let (_dir, lib, id) = seed();
    let home = lanes_home(&lib, &id);
    lines_in(
        &lib,
        &id,
        &home,
        &["甲线", "乙线", "丙线", "丁线", "戊线", "己线"],
    );
    view_on(&lib, &id, &home);
    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                library: Some(lib.clone()),
                book: Some(id.clone()),
                ..Services::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
        dr_view_timeline::init(cx);
        // The panel is open at once instead of sliding in.
        Settings::update(cx, |f| f.set(registry::REDUCE_MOTION, json!(true), None)).unwrap();
    });
    // The whole window: the shell's own panel, with its edge, over the
    // timeline it made.
    let (ws, cx) = cx.add_window_view(Workspace::new);
    cx.simulate_resize(size(px(1440.0), px(900.0)));
    wait(cx, |cx| {
        ws.read_with(cx, |ws, _| ws.bottom_view().is_some())
    });
    let t = ws
        .read_with(cx, |ws, _| ws.bottom_view())
        .unwrap()
        .downcast::<Timeline>()
        .unwrap();
    t.update(cx, |t, cx| t.select(VIEW.into(), cx));
    wait(cx, |cx| {
        cx.debug_bounds("v3-timeline-minimap").is_some()
            && t.read_with(cx, |t, _| {
                t.current_minimap_metrics()
                    .is_some_and(|m| m.max_scroll_x > 1.0 && m.max_scroll_y > 1.0)
            })
    });
    // Taller than the view's own least height, which a drag clamps to.
    ws.update(cx, |ws, cx| ws.set_bottom_height(280.0, cx));
    frame(cx);
    frame(cx);
    let height = |cx: &mut VisualTestContext| ws.read_with(cx, |ws, _| ws.bottom_height());
    let scrolled = |cx: &mut VisualTestContext| {
        t.read_with(cx, |t, _| {
            let m = t.current_minimap_metrics().unwrap();
            (m.scroll_x, m.scroll_y)
        })
    };
    let drag = |cx: &mut VisualTestContext, from: gpui::Point<Pixels>, dy: f32| {
        let none = Modifiers::none();
        cx.simulate_mouse_move(from, None, none);
        cx.simulate_mouse_down(from, MouseButton::Left, none);
        frame(cx);
        for part in [0.25, 0.5, 1.0] {
            let to = from + point(px(0.0), px(dy * part));
            cx.simulate_mouse_move(to, MouseButton::Left, none);
            frame(cx);
        }
        cx.simulate_mouse_up(from + point(px(0.0), px(dy)), MouseButton::Left, none);
        frame(cx);
    };

    let grip = bounds(cx, "bottom-panel-grip");
    let map = bounds(cx, "v3-timeline-minimap");
    assert!(
        map.top() < grip.bottom(),
        "the edge lies over the minimap's top: {grip:?} {map:?}"
    );
    assert_eq!(scrolled(cx), (0.0, 0.0));
    // Far right on the minimap, away from its frame: a press it takes jumps.
    let x = map.right() - px(20.0);
    let first = height(cx);
    let mut off = 0.5;
    while px(off) < grip.size.height {
        let top = bounds(cx, "bottom-panel-grip").top();
        drag(cx, point(x, top + px(off)), -40.0);
        assert_eq!(height(cx), first + 40.0, "{off} px into the edge, up");
        assert_eq!(scrolled(cx), (0.0, 0.0), "{off} px into the edge, up");
        let top = bounds(cx, "bottom-panel-grip").top();
        drag(cx, point(x, top + px(off)), 40.0);
        assert_eq!(height(cx), first, "{off} px into the edge, down");
        assert_eq!(scrolled(cx), (0.0, 0.0), "{off} px into the edge, down");
        off += 1.0;
    }

    // Just under the edge the minimap still jumps, and the height stays.
    let under = point(x, bounds(cx, "bottom-panel-grip").bottom() + px(1.0));
    cx.simulate_mouse_move(under, None, Modifiers::none());
    cx.simulate_mouse_down(under, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(under, MouseButton::Left, Modifiers::none());
    frame(cx);
    assert!(scrolled(cx).0 > 1.0, "the minimap jumped sideways");
    assert_eq!(height(cx), first);
}

// ---- the cards of a lane stand apart (2026-12-28) --------------------------
//
// 「之前底栏lane里面，0.1放了一堆挨得很近的Entry；……都重叠了。Hover它们重叠的
// 地方，会让所有重叠Entry的浮动菜单都显示出来。……也许应该禁止同一个lane里的node
// 相互重叠。」 The rule is the kernel's (`VIEW-LANE-CARDS-APART`); the timeline
// draws by the same one.

/// A view with one lane and `at.len()` chapters on it, at `at`.
fn chapters_at(lib: &Library, id: &str, at: &[f64]) -> (String, Vec<String>) {
    let home = lanes_home(lib, id);
    let manuscript = root_of(lib, id, "tpl-manuscript");
    let line = create(lib, id, Some(&home), TPL_STORYLINE, "甲线");
    view_on(lib, id, &home);
    let chapters = at
        .iter()
        .enumerate()
        .map(|(i, at)| {
            let chapter = create(
                lib,
                id,
                Some(&manuscript),
                TPL_CHAPTER,
                &format!("第{}章", i + 1),
            );
            call(
                lib,
                "timeline_view.place",
                json!({"book": id, "view": VIEW, "entry": chapter, "lane": line, "at": at}),
            );
            chapter
        })
        .collect();
    (line, chapters)
}

/// Stores `entry` at `at` as an older build or a merge of two devices left
/// it, without anything making way.
fn store_at(lib: &Library, id: &str, entry: &str, at: f64) {
    let entry = entry.to_owned();
    lib.library()
        .open_doc(&format!("book:{id}"), dr_store::OpenDoc::Existing)
        .unwrap()
        .write(dr_store::Origin::Import, move |doc| {
            doc.get_map("timeline_views")
                .ensure_mergeable_map(VIEW)
                .unwrap()
                .ensure_mergeable_map("placements")
                .unwrap()
                .ensure_mergeable_map(&entry)
                .unwrap()
                .insert("at", at)
                .unwrap();
        })
        .unwrap();
}

/// Where the book has each of `entries` on the scale.
fn stored_at(lib: &Library, id: &str, entries: &[String]) -> Vec<f64> {
    let book = lib.observe(&format!("book:{id}")).unwrap().value;
    let places = &book["timeline_views"][VIEW]["placements"];
    entries
        .iter()
        .map(|entry| places[entry]["at"].as_f64().unwrap())
        .collect()
}

/// Where the timeline has each of `entries` on the scale.
fn drawn_at(host: &Entity<Host>, entries: &[String], cx: &mut VisualTestContext) -> Vec<f64> {
    let timeline = host.read_with(cx, |h, _| h.timeline.clone());
    let lanes = timeline.read_with(cx, |t, _| t.lanes());
    entries
        .iter()
        .map(|entry| {
            let clip = lanes
                .iter()
                .flat_map(|lane| &lane.clips)
                .find(|clip| &clip.entry == entry);
            clip.expect("on the scale").at
        })
        .collect()
}

fn clips_of(cx: &mut VisualTestContext, line: &str, entries: &[String]) -> Vec<Bounds<Pixels>> {
    entries
        .iter()
        .map(|entry| bounds(cx, leak(format!("v3-clip-{line}-{entry}"))))
        .collect()
}

fn unit_of(host: &Entity<Host>, cx: &mut VisualTestContext) -> f32 {
    host.read_with(cx, |h, cx| h.timeline.read(cx).scale().unit())
}

/// Two cards a book has on each other are drawn apart, and only looking
/// writes nothing. Whatever the scale, one ends short of the next, so the
/// pointer is over one of them and opens one hover card.
#[gpui::test]
fn cards_stored_on_each_other_are_drawn_apart_and_open_one_hover_card(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (line, chapters) = chapters_at(&lib, &id, &[0.0, 10.0, 20.0]);
    store_at(&lib, &id, &chapters[1], 1.0);
    let (host, cx) = visual(cx, &lib, &id);
    open_view(&host, &lib, &id, cx);
    assert_eq!(drawn_at(&host, &chapters, cx), [0.0, 4.0, 20.0]);
    let unit = unit_of(&host, cx);
    let clips = clips_of(cx, &line, &chapters);
    assert!((f32::from(clips[1].left() - clips[0].left()) - 4.0 * unit).abs() < 0.5);
    let gap = clips[1].left() - clips[0].right();
    assert!(gap > px(1.5) && gap < px(3.5), "{gap:?} between the two");
    assert_eq!(stored_at(&lib, &id, &chapters), [0.0, 1.0, 20.0]);

    // Where the second used to lie on the first.
    let over = point(clips[0].left() + px(1.5 * unit), clips[0].center().y);
    cx.simulate_mouse_move(over, None, Modifiers::none());
    frame(cx);
    cx.executor().advance_clock(Duration::from_millis(400));
    // It is placed by where its card was drawn: a frame more.
    for _ in 0..3 {
        frame(cx);
    }
    let open: Vec<&String> = chapters
        .iter()
        .filter(|chapter| {
            cx.debug_bounds(leak(format!("v3-clip-hc-{line}-{chapter}-card-popup")))
                .is_some()
        })
        .collect();
    assert_eq!(
        open,
        [&chapters[0]],
        "one card open, the one under the hand"
    );
    cx.simulate_mouse_move(point(px(4.), px(4.)), None, Modifiers::none());
    frame(cx);

    // Pinched as far in as it goes a card would be wider than its place.
    let timeline = host.read_with(cx, |h, _| h.timeline.clone());
    for _ in 0..12 {
        wheel_zoom(cx, clips[0].center(), -400.0);
    }
    let unit = timeline.read_with(cx, |t, _| t.scale().unit());
    assert!(4.0 * unit < 14.0, "{unit}");
    let clips = clips_of(cx, &line, &chapters);
    assert!(clips[0].size.width > px(1.0));
    assert!(clips[0].right() < clips[1].left(), "{clips:?}");
}

/// ⌘ and the wheel over the lanes: the scale by `by`.
fn wheel_zoom(cx: &mut VisualTestContext, at: gpui::Point<Pixels>, by: f32) {
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.0), px(by))),
        modifiers: Modifiers {
            platform: true,
            ..Modifiers::none()
        },
        ..ScrollEvent::default()
    });
    frame(cx);
}

/// A card dragged along its lane: it shows where it would land and the
/// others have made way for it already. Let go, nothing jumps: not before
/// the write, and not when the book has it.
#[gpui::test]
fn the_others_make_way_under_the_hand_and_stay_there_when_it_lets_go(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (line, chapters) = chapters_at(&lib, &id, &[0.0, 5.0, 40.0]);
    let (host, cx) = visual(cx, &lib, &id);
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));
    open_view(&host, &lib, &id, cx);
    let unit = unit_of(&host, cx);
    let rest = clips_of(cx, &line, &chapters);
    // The third, 11 px in from its start once it is taken, to a unit after
    // the first's start.
    let from = point(rest[2].left() + px(20.), rest[2].center().y);
    let to = point(rest[0].left() + px(11. + unit), rest[0].center().y);
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        from - point(px(9.), px(0.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    frame(cx);
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    frame(cx);
    frame(cx);
    let held = clips_of(cx, &line, &chapters);
    let near = |a: Pixels, b: Pixels| (a - b).abs() < px(1.0);
    assert!(near(held[2].left(), rest[0].left() + px(unit)), "{held:?}");
    assert!(near(held[0].left(), held[2].left() + px(4.0 * unit)));
    assert!(near(held[1].left(), held[0].left() + px(4.0 * unit)));
    assert_eq!(stored_at(&lib, &id, &chapters), [0.0, 5.0, 40.0]);

    // Out of the lanes they are back; over them again they make way again.
    let header = point(to.x, bounds(cx, "v3-lane-rail").top() - px(10.));
    cx.simulate_mouse_move(header, MouseButton::Left, Modifiers::none());
    frame(cx);
    assert_eq!(clips_of(cx, &line, &chapters)[..2], rest[..2]);
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    frame(cx);
    assert_eq!(clips_of(cx, &line, &chapters), held);

    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    cx.update(|w, cx| w.draw(cx).clear(cx));
    let near_all = |now: &[Bounds<Pixels>]| {
        now.iter()
            .zip(&held)
            .all(|(now, held)| near(now.left(), held.left()) && near(now.right(), held.right()))
    };
    let dropped = clips_of(cx, &line, &chapters);
    assert!(near_all(&dropped), "{held:?} → {dropped:?}");
    let shown = drawn_at(&host, &chapters, cx);
    wait(cx, |_| stored_at(&lib, &id, &chapters)[2] != 40.0);
    assert_eq!(stored_at(&lib, &id, &chapters), shown);
    sync(&host, &lib, &id, cx);
    assert!(near_all(&clips_of(cx, &line, &chapters)));
    assert_eq!(drawn_at(&host, &chapters, cx), shown);
    // One undo takes the card and what made way back.
    lib.undo(&Actor::User).unwrap().unwrap();
    assert_eq!(stored_at(&lib, &id, &chapters), [0.0, 5.0, 40.0]);
}

/// What makes way slides there (the dock's pills do), and follows the hand
/// without lagging behind it.
#[gpui::test]
fn a_card_that_makes_way_slides_to_its_new_place(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (line, chapters) = chapters_at(&lib, &id, &[0.0, 40.0]);
    let (host, cx) = visual(cx, &lib, &id);
    open_view(&host, &lib, &id, cx);
    let start = Instant::now();
    dr_ui::anim::freeze(Some(start));
    frame(cx);
    let unit = unit_of(&host, cx);
    let rest = clips_of(cx, &line, &chapters);
    let from = point(rest[1].left() + px(20.), rest[1].center().y);
    let to = point(rest[0].left() + px(11. + unit), rest[0].center().y);
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        from - point(px(9.), px(0.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    frame(cx);
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    frame(cx);
    let first = clips_of(cx, &line, &chapters)[0].left();
    assert!(
        (first - rest[0].left()).abs() < px(1.0),
        "it starts where it was"
    );
    dr_ui::anim::freeze(Some(start + Duration::from_millis(120)));
    frame(cx);
    let on_its_way = clips_of(cx, &line, &chapters)[0].left();
    let there = rest[0].left() + px(5.0 * unit);
    assert!(
        on_its_way > first + px(1.0) && on_its_way < there,
        "{on_its_way:?}"
    );
    dr_ui::anim::freeze(Some(start + Duration::from_secs(2)));
    frame(cx);
    assert!((clips_of(cx, &line, &chapters)[0].left() - there).abs() < px(1.0));
    // Pushed on by the hand, it stays at the hand's card's end.
    cx.simulate_mouse_move(
        to + point(px(0.5 * unit), px(0.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    frame(cx);
    let pushed = clips_of(cx, &line, &chapters)[0].left();
    assert!((pushed - there - px(0.5 * unit)).abs() < px(1.0));
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    dr_ui::anim::freeze(None);
}

/// Pulled longer by its right edge a card pushes the ones after it; its left
/// edge stops where the card before it ends.
#[gpui::test]
fn a_cards_edges_push_what_is_after_it_and_stop_at_what_is_before(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (line, chapters) = chapters_at(&lib, &id, &[0.0, 6.0, 11.0]);
    let (host, cx) = visual(cx, &lib, &id);
    cx.update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));
    open_view(&host, &lib, &id, cx);
    let unit = unit_of(&host, cx);
    let edge = |which: &str| leak(format!("v3-resize-{which}{line}-{}", chapters[1]));
    let pull = |cx: &mut VisualTestContext, edge: &'static str, by: f32| {
        let at = bounds(cx, edge).center();
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        frame(cx);
        let to = at + point(px(by), px(0.));
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
        frame(cx);
        to
    };

    // Pressed and let go, an edge moves nothing.
    let at = pull(cx, edge(""), 0.0);
    assert_eq!(drawn_at(&host, &chapters, cx), [0.0, 6.0, 11.0]);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    frame(cx);

    sync(&host, &lib, &id, cx);
    let at = pull(cx, edge(""), 3.0 * unit);
    let while_held = drawn_at(&host, &chapters, cx);
    assert_eq!(while_held[..2], [0.0, 6.0]);
    assert!((while_held[2] - 13.0).abs() < 0.01, "{while_held:?}");
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    frame(cx);
    assert_eq!(drawn_at(&host, &chapters, cx), while_held, "nothing jumps");
    wait(cx, |_| stored_at(&lib, &id, &chapters)[2] != 11.0);
    assert_eq!(stored_at(&lib, &id, &chapters), while_held);
    sync(&host, &lib, &id, cx);

    let at = pull(cx, edge("start-"), -5.0 * unit);
    assert_eq!(drawn_at(&host, &chapters, cx)[..2], [0.0, 4.0]);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    frame(cx);
    wait(cx, |_| stored_at(&lib, &id, &chapters)[1] != 6.0);
    assert_eq!(stored_at(&lib, &id, &chapters)[..2], [0.0, 4.0]);
}
