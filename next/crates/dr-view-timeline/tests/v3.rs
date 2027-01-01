//! K4 G3 uses the shared v3 seed and real workspace commands. No second corpus.
use dr_doc::v3::novel::{TPL_CHAPTER, TPL_IDEA};
use dr_shell::{
    Services, SettingsFile, ShellInfo, Workspace,
    book::Book,
    pages::{BottomHost, PageViewHost},
    v3::EntryDrag,
};
use dr_view_timeline::v3::{Timeline, model};
use dr_workspace::{Actor, Workspace as Library};
use gpui::{Context, Entity, Render, TestAppContext, VisualTestContext, Window, div, prelude::*};
use serde_json::{Value, json};
use std::{
    rc::Rc,
    time::{Duration, Instant},
};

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

#[test]
fn lanes_use_membership_and_each_views_shared_position_only() {
    let (_dir, lib, id) = seed();
    let book = Book::load(&lib, &id).unwrap();
    let b = book.v3().unwrap();
    let mut view = b.timeline_views[0].clone();
    let member = view.placements[0].entry.clone();
    let original = view.placements[0].clone();
    let other = view
        .lanes
        .iter()
        .find(|l| **l != view.lanes[0])
        .unwrap()
        .clone();
    call(
        &lib,
        "membership.add",
        json!({"book":id,"host":other,"member":member}),
    );
    let updated = Book::load(&lib, &id).unwrap();
    let b = updated.v3().unwrap();
    let lanes = model::lanes(b, &view);
    let copies: Vec<_> = lanes
        .iter()
        .flat_map(|l| &l.clips)
        .filter(|p| p.entry == member)
        .collect();
    assert!(copies.len() >= 2);
    assert!(copies.iter().all(|p| **p == original));
    view.placements.clear();
    assert!(model::lanes(b, &view).iter().all(|l| l.clips.is_empty()));
    // Storylines have `level == false` by default (`V3-LEAF-NO-CHILDREN`); with `level` on an
    // entry can live under one, but a lane holds only what is hung on it (DV, 2026-11-16):
    // the resident gets no clip and no place on the scale.
    let lane = &view.lanes[0];
    assert!(
        lib.call(
            &Actor::User,
            "entry.create",
            json!({"book":id,"parent":lane,"title":"Rejected leaf resident","template":TPL_CHAPTER}),
        )
        .is_err()
    );
    call(
        &lib,
        "entry.set_level",
        json!({"book":id,"id":lane,"level":true}),
    );
    let resident = call(
        &lib,
        "entry.create",
        json!({"book":id,"parent":lane,"title":"Synthetic resident","template":TPL_CHAPTER}),
    );
    let next = Book::load(&lib, &id).unwrap();
    let next_v = next.v3().unwrap();
    let rendered = model::lanes(next_v, &next_v.timeline_views[0]);
    assert!(rendered.iter().any(|l| l.id == *lane));
    assert!(
        rendered
            .iter()
            .all(|l| l.clips.iter().all(|p| p.entry != resident["id"]))
    );
    assert!(
        next_v.timeline_views[0]
            .placements
            .iter()
            .all(|p| p.entry != resident["id"])
    );
    lib.shutdown().unwrap();
}

struct Host {
    timeline: Entity<Timeline>,
    _workspace: Entity<Workspace>,
    drag: Option<EntryDrag>,
}
impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .when_some(self.drag.clone(), |el, drag| {
                el.child(
                    div()
                        .id("g3-test-drag-source")
                        .debug_selector(|| "g3-test-drag-source".into())
                        .w(gpui::px(200.))
                        .h(gpui::px(30.))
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
        div().size(gpui::px(1.))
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
        assert!(Instant::now() < until, "v3 timeline timed out");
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
        )
    });
    let book = Rc::new(Book::load(lib, id).unwrap());
    cx.add_window_view(|w, cx| {
        let ws = cx.new(|cx| Workspace::new(w, cx));
        let host = BottomHost {
            workspace: ws.downgrade(),
            library: Some(lib.clone()),
            book_id: id.to_owned(),
            book,
        };
        Host {
            timeline: cx.new(|_| Timeline::new(&host)),
            _workspace: ws,
            drag: None,
        }
    })
}

fn drag_to_lane(host: &Entity<Host>, drag: EntryDrag, lane: &str, cx: &mut VisualTestContext) {
    use gpui::{Modifiers, MouseButton, point, px};
    host.update(cx, |h, cx| {
        h.drag = Some(drag);
        cx.notify();
    });
    frame(cx);
    let source = cx.debug_bounds("g3-test-drag-source").unwrap().center();
    // The middle of the lane in sight: its paper reaches past the panel's
    // right edge (2026-12-03), further once the scale is pinched out, so
    // its own centre is off to the right.
    let track = cx
        .debug_bounds(Box::leak(format!("v3-track-{lane}").into_boxed_str()))
        .unwrap();
    let right = cx.update(|w, _| w.viewport_size().width);
    let target = point(
        track.center().x.min((track.left() + right) / 2.),
        track.center().y,
    );
    cx.simulate_mouse_down(source, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        source + point(px(8.), px(0.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    frame(cx);
    cx.simulate_mouse_move(target, MouseButton::Left, Modifiers::none());
    frame(cx);
    cx.simulate_mouse_up(target, MouseButton::Left, Modifiers::none());
    frame(cx);
}

#[gpui::test]
fn shared_entry_drop_preserves_residence_and_rejects_other_libraries_owners_and_versions(
    cx: &mut TestAppContext,
) {
    let (_dir, lib, id) = seed();
    let (_other_dir, other_lib, same_id) = seed();
    assert_eq!(id, same_id);
    let before = Book::load(&lib, &id).unwrap();
    let b = before.v3().unwrap();
    let source = b
        .entries
        .iter()
        .find(|e| e.template.as_deref() == Some(TPL_IDEA))
        .unwrap()
        .clone();
    let view = b.timeline_views[0].clone();
    let lane = view.lanes[0].clone();
    let (host, cx) = visual(cx, &lib, &id);
    let ws = host.read_with(cx, |h, _| h._workspace.clone());
    wait(cx, |cx| ws.read_with(cx, |ws, _| ws.book.v3().is_some()));
    let page = PageViewHost {
        workspace: ws.downgrade(),
        library: lib.clone(),
        book_id: id.clone(),
        book: ws.read_with(cx, |ws, _| ws.book.clone()),
    };
    let other_owner = cx.update(|w, cx| cx.new(|cx| Workspace::new(w, cx)));
    for foreign in [
        PageViewHost {
            library: other_lib.clone(),
            ..page.clone()
        },
        PageViewHost {
            workspace: other_owner.downgrade(),
            ..page.clone()
        },
        PageViewHost {
            book_id: "different-book".into(),
            ..page.clone()
        },
    ] {
        let before = lib.observe(&format!("book:{id}")).unwrap();
        drag_to_lane(
            &host,
            EntryDrag::new(foreign, &source.id, &source.title),
            &lane,
            cx,
        );
        assert_eq!(
            lib.observe(&format!("book:{id}")).unwrap().version,
            before.version
        );
    }
    let mut drag = EntryDrag::new(page.clone(), &source.id, &source.title);
    drag.span = Some(7.);
    drag.set_grab(12.);
    drag_to_lane(&host, drag, &lane, cx);
    wait(cx, |_| {
        call(&lib, "timeline_view.list", json!({"book":id}))[0]["placements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["entry"] == source.id && p["span"] == 7.)
    });
    let actual = call(&lib, "entry.get", json!({"book":id,"id":source.id}));
    assert_eq!(actual["parent"], json!(source.parent));
    assert_eq!(actual["pos"], source.pos);
    assert_eq!(actual["primary"], json!(source.primary));
    assert!(
        call(&lib, "membership.list", json!({"book":id}))
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["host"] == lane && m["member"] == source.id)
    );
    refresh(&host, &lib, &id, cx);
    let before = lib.observe(&format!("book:{id}")).unwrap();
    drag_to_lane(
        &host,
        EntryDrag::new(page, &source.id, &source.title),
        &view.lanes[1],
        cx,
    );
    assert_eq!(
        lib.observe(&format!("book:{id}")).unwrap().version,
        before.version
    );
    assert_eq!(
        call(
            &other_lib,
            "entry.get",
            json!({"book":same_id,"id":source.id})
        )["title"],
        source.title
    );
}

#[gpui::test]
fn placement_uses_the_displayed_frontier_before_the_backend_write(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let b = Book::load(&lib, &id).unwrap();
    let book = b.v3().unwrap();
    let view = book.timeline_views[0].clone();
    let entry = book
        .entries
        .iter()
        .find(|e| e.template.as_deref() == Some(TPL_IDEA))
        .unwrap()
        .id
        .clone();
    let (host, cx) = visual(cx, &lib, &id);
    let t = host.read_with(cx, |h, _| h.timeline.clone());
    call(
        &lib,
        "timeline_view.rename",
        json!({"book":id,"view":view.id,"name":"Synthetic peer view name"}),
    );
    rejected_without_book_write(&host, &lib, &id, cx, |t, cx| {
        t.update(cx, |t, cx| {
            t.place(
                entry.clone(),
                Some(view.lanes[0].clone()),
                23.,
                Some(5.),
                cx,
            )
        })
    });
    refresh(&host, &lib, &id, cx);
    t.update(cx, |t, cx| {
        t.place(
            entry.clone(),
            Some(view.lanes[0].clone()),
            23.,
            Some(5.),
            cx,
        )
    });
    wait(cx, |_| {
        call(&lib, "timeline_view.list", json!({"book":id}))[0]["placements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["entry"] == entry && p["at"] == 23.)
    });
    assert_eq!(
        call(&lib, "timeline_view.list", json!({"book":id}))[0]["name"],
        "Synthetic peer view name"
    );
}
fn refresh(host: &Entity<Host>, lib: &Library, id: &str, cx: &mut VisualTestContext) {
    let book = Rc::new(Book::load(lib, id).unwrap());
    let (timeline, workspace) =
        host.read_with(cx, |h, _| (h.timeline.clone(), h._workspace.downgrade()));
    timeline.update(cx, |t, cx| {
        t.refresh(
            &BottomHost {
                workspace,
                library: Some(lib.clone()),
                book_id: id.to_owned(),
                book,
            },
            cx,
        )
    });
}

#[gpui::test]
fn placement_is_one_undo_preserves_residence_and_removes_only_orphaned_view_positions(
    cx: &mut TestAppContext,
) {
    let (_dir, lib, id) = seed();
    let before = Book::load(&lib, &id).unwrap();
    let b = before.v3().unwrap();
    let entry = b
        .entries
        .iter()
        .find(|e| e.template.as_deref() == Some(TPL_IDEA))
        .unwrap()
        .clone();
    let view = b.timeline_views[0].clone();
    let first = view.lanes[0].clone();
    let second = view.lanes[1].clone();
    let (host, cx) = visual(cx, &lib, &id);
    let t = host.read_with(cx, |h, _| h.timeline.clone());
    t.update(cx, |t, cx| {
        t.place(entry.id.clone(), Some(first.clone()), 12.5, Some(8.), cx)
    });
    wait(cx, |_| {
        call(&lib, "timeline_view.list", json!({"book":id}))[0]["placements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["entry"] == entry.id)
    });
    let actual = call(&lib, "entry.get", json!({"book":id,"id":entry.id}));
    assert_eq!(actual["parent"], json!(entry.parent));
    assert_eq!(actual["pos"], entry.pos);
    assert_eq!(actual["primary"], json!(entry.primary));
    lib.undo(&Actor::User).unwrap().unwrap();
    assert!(
        !call(&lib, "membership.list", json!({"book":id}))
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["member"] == entry.id && m["host"] == first)
    );
    assert!(
        !call(&lib, "timeline_view.list", json!({"book":id}))[0]["placements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["entry"] == entry.id)
    );
    lib.redo(&Actor::User).unwrap().unwrap();
    refresh(&host, &lib, &id, cx);
    t.update(cx, |t, cx| {
        t.place(entry.id.clone(), Some(second.clone()), 333., Some(12.), cx)
    });
    wait(cx, |_| {
        call(&lib, "timeline_view.list", json!({"book":id}))[0]["placements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["entry"] == entry.id && p["at"] == 333.)
    });
    refresh(&host, &lib, &id, cx);
    let copies = t.read_with(cx, |t, _| {
        t.lanes()
            .into_iter()
            .flat_map(|l| l.clips)
            .filter(|p| p.entry == entry.id)
            .collect::<Vec<_>>()
    });
    assert_eq!(copies.len(), 2);
    assert!(copies.iter().all(|p| p.at == 333. && p.span == Some(12.)));
    // A second view of its own: it binds a level of its own, so its one lane
    // is a storyline living there and nothing the first view shows
    // (2026-12-04 作者定：视图绑一个层级). The idea is hung on that lane too,
    // with a place of its own in that view.
    let indep_home = call(
        &lib,
        "entry.create",
        json!({"book":id,"parent":b.roots[0],"template":"tpl-group","title":"Synthetic independent lanes"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let indep_lane = call(
        &lib,
        "entry.create",
        json!({"book":id,"parent":indep_home,"template":"tpl-storyline","title":"Synthetic independent lane"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    call(
        &lib,
        "membership.add",
        json!({"book":id,"host":indep_lane,"member":entry.id}),
    );
    call(
        &lib,
        "timeline_view.put",
        json!({"book":id,"view":{"id":"independent-view","name":"Synthetic independent view","level":indep_home,"placements":[{"entry":entry.id,"at":99.,"span":4.}]}}),
    );
    // Taking it off that lane orphans its place in that view alone: the
    // first view's place stays, because it is still hung on two lanes there.
    call(
        &lib,
        "membership.remove",
        json!({"book":id,"host":indep_lane,"member":entry.id}),
    );
    let views = call(&lib, "timeline_view.list", json!({"book":id}));
    let views = views.as_array().unwrap();
    assert!(
        views.iter().find(|v| v["id"] == view.id).unwrap()["placements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["entry"] == entry.id)
    );
    assert!(
        !views
            .iter()
            .find(|v| v["id"] == "independent-view")
            .unwrap()["placements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["entry"] == entry.id)
    );
    // The same from the panel: off the first lane, and the place stays
    // while the second lane still holds it.
    t.update(cx, |t, cx| {
        t.remove_entry(entry.id.clone(), first.clone(), cx)
    });
    wait(cx, |_| {
        !call(&lib, "membership.list", json!({"book":id}))
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["member"] == entry.id && m["host"] == first)
    });
    assert!(
        call(&lib, "timeline_view.list", json!({"book":id}))
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["id"] == view.id)
            .unwrap()["placements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["entry"] == entry.id),
        "the place stays while the second lane still holds it"
    );
    t.update(cx, |t, cx| {
        t.remove_entry(entry.id.clone(), second.clone(), cx)
    });
    wait(cx, |_| {
        !call(&lib, "timeline_view.list", json!({"book":id}))
            .as_array()
            .unwrap()
            .iter()
            .any(|v| {
                v["placements"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|p| p["entry"] == entry.id)
            })
    });
    let after = call(&lib, "entry.get", json!({"book":id,"id":entry.id}));
    assert_eq!(after["parent"], actual["parent"]);
    assert_eq!(after["pos"], actual["pos"]);
}

/// Two pins close together on the scale: the first one's label is cut where
/// the second starts instead of printing over it; the last label on the
/// scale is not cut at all.
#[gpui::test]
fn a_pin_label_gives_way_to_the_next_pin(cx: &mut TestAppContext) {
    use dr_workspace::commands::v3::types::TimelinePin;
    let (_dir, lib, id) = seed();
    let (host, cx) = visual(cx, &lib, &id);
    let t = host.read_with(cx, |h, _| h.timeline.clone());
    let label = "有一年的春天，他醉醺醺的在街上走";
    let pins = [
        // 1.5 units apart: 30 px at the bar's first scale (100 px a tick
        // since 2026-12-04; these were 6 units apart, 28.8 px at 24).
        ("pin-near-a", 30.0),
        ("pin-near-b", 31.5),
        ("pin-far", 400.0),
    ];
    for (pin, at) in pins {
        t.update(cx, |t, cx| {
            t.put_pin(
                TimelinePin {
                    id: pin.to_owned(),
                    at,
                    span: None,
                    label: label.into(),
                    color: None,
                    row: None,
                    entry: None,
                },
                cx,
            );
        });
        wait(cx, |_| {
            call(&lib, "timeline_view.list", json!({"book":id}))[0]["pins"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["id"] == pin)
        });
    }
    refresh(&host, &lib, &id, cx);
    wait(cx, |cx| cx.debug_bounds("v3-pin-pin-near-b").is_some());
    let a = cx.debug_bounds("v3-pin-pin-near-a").unwrap();
    let b = cx.debug_bounds("v3-pin-pin-near-b").unwrap();
    assert!(a.left() < b.left());
    assert!(
        (a.top() - b.top()).abs() < gpui::px(1.0),
        "nearby pins stay on the same explicit layer: {a:?} {b:?}"
    );
    assert!(
        a.size.width < b.size.width,
        "first pin gives way to the next pin on the same layer: {a:?} {b:?}"
    );
    assert!(
        (cx.debug_bounds("v3-time-ruler").unwrap().size.height - gpui::px(model::RULER)).abs()
            < gpui::px(1.0),
        "nearby pins do not auto-create ruler layers"
    );
}

#[gpui::test]
fn time_pin_fields_merge_in_order_without_losing_label_colour_or_binding(cx: &mut TestAppContext) {
    use dr_view_timeline::v3::PinEdit;
    use dr_workspace::commands::v3::types::TimelinePin;
    let (_dir, lib, id) = seed();
    let before = Book::load(&lib, &id).unwrap();
    let b = before.v3().unwrap();
    let count = b.timeline_views[0].pins.len();
    let entry = b.entries[0].id.clone();
    let (host, cx) = visual(cx, &lib, &id);
    let t = host.read_with(cx, |h, _| h.timeline.clone());
    let pin = "synthetic-g3-pin".to_owned();
    t.update(cx, |t, cx| {
        t.put_pin(
            TimelinePin {
                id: pin.clone(),
                at: 1.,
                span: None,
                label: "Synthetic pin".into(),
                color: None,
                row: None,
                entry: None,
            },
            cx,
        );
        t.edit_pin(
            pin.clone(),
            PinEdit::Label("Synthetic renamed pin".into()),
            cx,
        );
        t.edit_pin(pin.clone(), PinEdit::Color(Some("#123456".into())), cx);
        t.edit_pin(pin.clone(), PinEdit::Bind(Some(entry.clone())), cx);
        t.edit_pin(
            pin.clone(),
            PinEdit::Move {
                at: 4.5,
                row: Some(1),
            },
            cx,
        );
        t.edit_pin(pin.clone(), PinEdit::At(-3.5), cx);
    });
    wait(cx, |_| {
        call(&lib, "timeline_view.list", json!({"book":id}))[0]["pins"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == pin && p["at"] == -3.5)
    });
    let pins = call(&lib, "timeline_view.list", json!({"book":id}));
    let pins = pins[0]["pins"].as_array().unwrap();
    let actual = pins.iter().find(|p| p["id"] == pin).unwrap();
    assert_eq!(actual["label"], "Synthetic renamed pin");
    assert_eq!(actual["color"], "#123456");
    assert_eq!(actual["entry"], entry);
    assert_eq!(actual["row"], 1);
    lib.undo(&Actor::User).unwrap().unwrap();
    let pins = call(&lib, "timeline_view.list", json!({"book":id}));
    let actual = pins[0]["pins"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == pin)
        .unwrap();
    assert_eq!(actual["at"], 4.5);
    assert_eq!(actual["row"], 1);
    assert_eq!(actual["label"], "Synthetic renamed pin");
    assert_eq!(actual["entry"], entry);
    t.update(cx, |t, cx| {
        t.edit_pin(
            pin.clone(),
            PinEdit::Move {
                at: -3.5,
                row: None,
            },
            cx,
        );
    });
    wait(cx, |_| {
        call(&lib, "timeline_view.list", json!({"book":id}))[0]["pins"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == pin && p["at"] == -3.5 && p["row"].is_null())
    });
    t.update(cx, |t, cx| t.edit_pin(pin.clone(), PinEdit::Bind(None), cx));
    wait(cx, |_| {
        call(&lib, "timeline_view.list", json!({"book":id}))[0]["pins"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == pin && p["entry"].is_null())
    });
    t.update(cx, |t, cx| t.delete_pin(pin.clone(), cx));
    wait(cx, |_| {
        call(&lib, "timeline_view.list", json!({"book":id}))[0]["pins"]
            .as_array()
            .unwrap()
            .len()
            == count
    });
}

#[gpui::test]
fn queued_view_and_lane_edits_preserve_memberships_and_other_views(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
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
                ..Services::default()
            },
            SettingsFile::in_memory(),
            cx,
        )
    });
    // A level of the book's own with two lanes living in it, for the view
    // to bind instead (2026-12-04 作者定：视图绑一个层级).
    let home2 = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": null, "title": "另一层", "template": "tpl-group"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let alt: Vec<String> = ["甲线", "乙线"]
        .iter()
        .map(|title| {
            call(
                &lib,
                "entry.create",
                json!({"book": id, "parent": home2, "title": title, "template": "tpl-storyline"}),
            )["id"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    let book = Rc::new(Book::load(&lib, &id).unwrap());
    let original = book.v3().unwrap().timeline_views[0].clone();
    let memberships = book.v3().unwrap().memberships.clone();
    let (host, cx) = cx.add_window_view(|w, cx| {
        let ws = cx.new(|cx| Workspace::new(w, cx));
        let host = BottomHost {
            workspace: ws.downgrade(),
            library: Some(lib.clone()),
            book_id: id.clone(),
            book: book.clone(),
        };
        Host {
            timeline: cx.new(|_| Timeline::new(&host)),
            _workspace: ws,
            drag: None,
        }
    });
    let t = host.read_with(cx, |h, _| h.timeline.clone());
    t.update(cx, |t, cx| {
        t.create_view("synthetic-view".into(), "Synthetic view".into(), cx)
    });
    wait(cx, |_| {
        call(&lib, "timeline_view.list", json!({"book":id}))
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["id"] == "synthetic-view")
    });
    // Each accepted action is followed by a fresh displayed snapshot.
    let refresh = |cx: &mut VisualTestContext| {
        let book = Rc::new(Book::load(&lib, &id).unwrap());
        let ws = host.read_with(cx, |h, _| h._workspace.downgrade());
        let host = BottomHost {
            workspace: ws,
            library: Some(lib.clone()),
            book_id: id.clone(),
            book,
        };
        t.update(cx, |t, cx| t.refresh(&host, cx));
    };
    let lanes_of = |view: &str| -> Vec<String> {
        call(&lib, "timeline_view.list", json!({"book":id}))
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["id"] == view)
            .unwrap()["lanes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l.as_str().unwrap().to_owned())
            .collect()
    };
    // A new view binds the level the one on screen binds, so it starts with
    // the same lanes (2026-12-04 作者定：视图绑一个层级).
    assert_eq!(lanes_of("synthetic-view"), original.lanes);
    refresh(cx);
    // Creating a new view from `home2` leaves both `original` and `synthetic-view`
    // untouched and switches selection to the new view.
    t.update(cx, |t, cx| t.create_view_from_level(home2.clone(), cx));
    wait(cx, |_| {
        call(&lib, "timeline_view.list", json!({"book":id}))
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["level"] == home2)
    });
    let home2_view = call(&lib, "timeline_view.list", json!({"book":id}))
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["level"] == home2)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(lanes_of(&home2_view), alt);
    refresh(cx);
    wait(cx, |cx| {
        t.read_with(cx, |t, _| t.view().is_some_and(|v| v.id == home2_view))
    });
    t.update(cx, |t, cx| t.reorder_lane(alt[1].clone(), -1, cx));
    wait(cx, |_| lanes_of(&home2_view)[0] == alt[1]);
    let book = Book::load(&lib, &id).unwrap();
    assert_eq!(book.v3().unwrap().memberships, memberships);
    assert_eq!(
        book.v3()
            .unwrap()
            .timeline_views
            .iter()
            .find(|v| v.id == original.id)
            .unwrap(),
        &original
    );
    t.update(cx, |t, cx| t.delete_view(cx));
    wait(cx, |_| {
        call(&lib, "timeline_view.list", json!({"book":id}))
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| v["deleted_at"].is_null())
            .count()
            == 2
    });
    refresh(cx);
    t.update(cx, |t, cx| {
        t.select("synthetic-view".into(), cx);
        t.delete_view(cx);
    });
    wait(cx, |_| {
        call(&lib, "timeline_view.list", json!({"book":id}))
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| v["deleted_at"].is_null())
            .count()
            == 1
    });
    // A local level rebind retains already-hidden positions and all pins.
    call(
        &lib,
        "entry.trash",
        json!({"book":id,"id":original.placements[0].entry}),
    );
    let before =
        lib.observe(&format!("book:{id}")).unwrap().value["timeline_views"][&original.id].clone();
    call(
        &lib,
        "timeline_view.set_level",
        json!({"book":id,"view":original.id,"level":home2}),
    );
    refresh(cx);
    let mut lanes = lanes_of(&original.id);
    lanes.sort();
    let mut want = alt.clone();
    want.sort();
    assert_eq!(lanes, want);
    let after =
        lib.observe(&format!("book:{id}")).unwrap().value["timeline_views"][&original.id].clone();
    assert_eq!(
        after["placements"][&original.placements[0].entry],
        before["placements"][&original.placements[0].entry]
    );
    assert_eq!(after["pins"], before["pins"]);
    cx.update(|_, cx| {
        let temporary_host = BottomHost {
            workspace: host.read(cx)._workspace.downgrade(),
            library: Some(lib.clone()),
            book_id: id.clone(),
            book: Rc::new(Book::load(&lib, &id).unwrap()),
        };
        let temporary = cx.new(|_| Timeline::new(&temporary_host));
        temporary.update(cx, |t, cx| {
            t.create_view("drained-one".into(), "Synthetic queued one".into(), cx);
            t.create_view("drained-two".into(), "Synthetic queued two".into(), cx);
        });
        // Dropping the last view handle must not cancel either accepted write.
    });
    wait(cx, |_| {
        call(&lib, "timeline_view.list", json!({"book":id}))
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["id"] == "drained-two")
    });
    let views = call(&lib, "timeline_view.list", json!({"book":id}));
    assert!(
        views
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["id"] == "drained-one")
    );
}

fn pin_only_target(
    lib: &Library,
    book: &str,
) -> (
    dr_workspace::commands::v3::types::TimelineView,
    String,
    String,
) {
    let before = Book::load(lib, book).unwrap();
    let view = before.v3().unwrap().timeline_views[0].clone();
    let target = call(lib, "entry.create", json!({"book":book,"parent":null,"template":TPL_CHAPTER,"title":"Synthetic pin-only target"}))["id"].as_str().unwrap().to_owned();
    let pin = "synthetic-hidden-binding".to_owned();
    call(
        lib,
        "timeline_view.put_pin",
        json!({"book":book,"view":view.id,"pin":{"id":pin,"at":3.,"label":"Synthetic recoverable pin","color":"#123456","entry":target}}),
    );
    let before = Book::load(lib, book).unwrap();
    (before.v3().unwrap().timeline_views[0].clone(), target, pin)
}

fn rejected_without_book_write(
    host: &Entity<Host>,
    lib: &Library,
    book: &str,
    cx: &mut VisualTestContext,
    action: impl FnOnce(&Entity<Timeline>, &mut VisualTestContext),
) {
    host.update(cx, |h, cx| {
        h._workspace.update(cx, |w, cx| {
            w.toast = None;
            cx.notify();
        })
    });
    let before = lib.observe(&format!("book:{book}")).unwrap();
    let timeline = host.read_with(cx, |h, _| h.timeline.clone());
    action(&timeline, cx);
    wait(cx, |cx| {
        host.read_with(cx, |h, cx| h._workspace.read(cx).toast.is_some())
    });
    let after = lib.observe(&format!("book:{book}")).unwrap();
    assert_eq!(
        after.version, before.version,
        "a rejected edit committed a book write"
    );
    assert_eq!(
        after.value, before.value,
        "a rejected edit changed retained data"
    );
}

#[gpui::test]
fn local_view_edits_keep_equal_count_hidden_pin_binding(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, target, pin) = pin_only_target(&lib, &id);
    call(&lib, "entry.trash", json!({"book":id,"id":target}));
    let raw = lib.observe(&format!("book:{id}")).unwrap().value["timeline_views"][&view.id].clone();
    let listed = call(&lib, "timeline_view.list", json!({"book":id}));
    for field in ["placements", "pins"] {
        assert_eq!(
            raw[field].as_object().unwrap().len(),
            listed[0][field].as_array().unwrap().len()
        );
    }
    // The lanes are not the view's own data: they are the entries living in
    // the level it binds (2026-12-04 作者定：视图绑一个层级).
    let level = view.level.clone().expect("the seeded view binds a level");
    assert_eq!(
        listed[0]["lanes"],
        json!(Book::load(&lib, &id).unwrap().v3().unwrap().levels[&level].children)
    );
    assert!(
        listed[0]["pins"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == pin)
            .unwrap()["entry"]
            .is_null()
    );
    let (host, cx) = visual(cx, &lib, &id);
    let t = host.read_with(cx, |h, _| h.timeline.clone());
    t.update(cx, |t, cx| t.reorder_lane(view.lanes[0].clone(), 1, cx));
    wait(cx, |_| {
        call(&lib, "timeline_view.list", json!({"book":id}))[0]["lanes"][0] == view.lanes[1]
    });
    refresh(&host, &lib, &id, cx);
    // Creating a new view from another level leaves the original view and its
    // hidden pin binding completely untouched.
    let manuscript = Book::load(&lib, &id)
        .unwrap()
        .v3()
        .unwrap()
        .entries
        .iter()
        .find(|e| e.template.as_deref() == Some("tpl-manuscript") && e.parent.is_none())
        .unwrap()
        .id
        .clone();
    t.update(cx, |t, cx| t.create_view_from_level(manuscript.clone(), cx));
    wait(cx, |_| {
        call(&lib, "timeline_view.list", json!({"book":id}))
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["level"] == json!(manuscript))
    });
    refresh(&host, &lib, &id, cx);
    t.update(cx, |t, cx| t.select(view.id.clone(), cx));
    refresh(&host, &lib, &id, cx);
    cx.update(|w, cx| t.update(cx, |t, cx| t.rename(false, w, cx)));
    frame(cx);
    cx.simulate_input("Synthetic local rename");
    cx.simulate_keystrokes("enter");
    wait(cx, |_| {
        call(&lib, "timeline_view.list", json!({"book":id}))[0]["name"] == "Synthetic local rename"
    });
    let after =
        lib.observe(&format!("book:{id}")).unwrap().value["timeline_views"][&view.id].clone();
    assert_eq!(after["pins"], raw["pins"]);
    call(&lib, "entry.restore", json!({"book":id,"id":target}));
    assert_eq!(
        call(&lib, "timeline_view.list", json!({"book":id}))[0]["pins"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == pin)
            .unwrap()["entry"],
        target
    );
}

#[gpui::test]
fn rename_keeps_its_displayed_guard_through_refresh_and_only_explicit_retry_rebases(
    cx: &mut TestAppContext,
) {
    let (_dir, lib, id) = seed();
    let (view, _target, pin) = pin_only_target(&lib, &id);
    let (host, cx) = visual(cx, &lib, &id);
    let t = host.read_with(cx, |h, _| h.timeline.clone());
    cx.update(|w, cx| t.update(cx, |t, cx| t.rename(false, w, cx)));
    frame(cx);
    cx.simulate_input("Synthetic retained draft");
    call(
        &lib,
        "timeline_view.put_pin",
        json!({"book":id,"view":view.id,"pin":{"id":pin,"at":42.,"label":"Synthetic external update","color":"#654321"}}),
    );
    refresh(&host, &lib, &id, cx);
    frame(cx);
    rejected_without_book_write(&host, &lib, &id, cx, |_, cx| {
        cx.simulate_keystrokes("enter")
    });
    let before = lib.observe(&format!("book:{id}")).unwrap();
    let focus = cx.update(|_, cx| cx.focus_handle());
    cx.update(|w, cx| focus.focus(w, cx));
    frame(cx);
    assert_eq!(
        lib.observe(&format!("book:{id}")).unwrap().version,
        before.version,
        "blur must not retry a failed draft"
    );
    cx.simulate_click(
        gpui::point(gpui::px(50.), gpui::px(15.)),
        gpui::Modifiers::none(),
    );
    cx.simulate_keystrokes("enter");
    wait(cx, |_| {
        call(&lib, "timeline_view.list", json!({"book":id}))[0]["name"]
            == "Synthetic retained draft"
    });
    let after =
        lib.observe(&format!("book:{id}")).unwrap().value["timeline_views"][&view.id].clone();
    assert_eq!(after["pins"][&pin]["label"], "Synthetic external update");
    assert_eq!(after["pins"][&pin]["at"], 42.);
}

#[gpui::test]
fn creation_cannot_replace_an_existing_pin(cx: &mut TestAppContext) {
    use dr_view_timeline::v3::PinEdit;
    let (_dir, lib, id) = seed();
    let (view, target, pin) = pin_only_target(&lib, &id);
    let original = view.pins.iter().find(|p| p.id == pin).unwrap().clone();
    call(&lib, "entry.trash", json!({"book":id,"id":target}));
    let (host, cx) = visual(cx, &lib, &id);
    rejected_without_book_write(&host, &lib, &id, cx, |t, cx| {
        let mut stale = original.clone();
        stale.entry = None;
        t.update(cx, |t, cx| t.put_pin(stale, cx));
    });
    call(&lib, "entry.restore", json!({"book":id,"id":target}));
    refresh(&host, &lib, &id, cx);
    let t = host.read_with(cx, |h, _| h.timeline.clone());
    t.update(cx, |t, cx| {
        t.edit_pin(
            pin.clone(),
            PinEdit::Label("Synthetic accepted rename".into()),
            cx,
        )
    });
    wait(cx, |_| {
        lib.observe(&format!("book:{id}")).unwrap().value["timeline_views"][&view.id]["pins"][&pin]
            ["label"]
            == "Synthetic accepted rename"
    });
    let actual =
        lib.observe(&format!("book:{id}")).unwrap().value["timeline_views"][&view.id]["pins"][&pin]
            .clone();
    assert_eq!(actual["entry"], target);
    assert_eq!(actual["at"], original.at);
    assert_eq!(actual["color"], json!(original.color));
}

#[gpui::test]
fn hidden_lanes_and_placements_survive_local_rename_and_unrelated_pin_edits(
    cx: &mut TestAppContext,
) {
    use dr_view_timeline::v3::PinEdit;
    let (_dir, lib, id) = seed();
    let (view, _target, pin) = pin_only_target(&lib, &id);
    let (host, cx) = visual(cx, &lib, &id);
    let t = host.read_with(cx, |h, _| h.timeline.clone());
    for (i, hidden) in [&view.lanes[0], &view.placements[0].entry]
        .into_iter()
        .enumerate()
    {
        call(&lib, "entry.trash", json!({"book":id,"id":hidden}));
        refresh(&host, &lib, &id, cx);
        let before =
            lib.observe(&format!("book:{id}")).unwrap().value["timeline_views"][&view.id].clone();
        cx.update(|w, cx| t.update(cx, |t, cx| t.rename(false, w, cx)));
        frame(cx);
        let name = format!("Synthetic hidden-data rename {i}");
        cx.simulate_input(&name);
        cx.simulate_keystrokes("enter");
        wait(cx, |_| {
            call(&lib, "timeline_view.list", json!({"book":id}))[0]["name"] == name
        });
        let after =
            lib.observe(&format!("book:{id}")).unwrap().value["timeline_views"][&view.id].clone();
        for field in ["lanes", "placements", "pins"] {
            assert_eq!(after[field], before[field]);
        }
        call(&lib, "entry.restore", json!({"book":id,"id":hidden}));
        refresh(&host, &lib, &id, cx);
    }
    call(
        &lib,
        "entry.trash",
        json!({"book":id,"id":view.placements[0].entry}),
    );
    refresh(&host, &lib, &id, cx);
    let before =
        lib.observe(&format!("book:{id}")).unwrap().value["timeline_views"][&view.id].clone();
    t.update(cx, |t, cx| {
        t.edit_pin(pin.clone(), PinEdit::Color(Some("#234567".into())), cx)
    });
    wait(cx, |_| {
        lib.observe(&format!("book:{id}")).unwrap().value["timeline_views"][&view.id]["pins"][&pin]
            ["color"]
            == "#234567"
    });
    call(
        &lib,
        "entry.restore",
        json!({"book":id,"id":view.placements[0].entry}),
    );
    assert_eq!(
        lib.observe(&format!("book:{id}")).unwrap().value["timeline_views"][&view.id]["placements"],
        before["placements"]
    );
}

#[gpui::test]
fn independently_successful_controls_merge_pin_fields_and_preserve_external_placements(
    cx: &mut TestAppContext,
) {
    use dr_view_timeline::v3::PinEdit;
    let (_dir, lib, id) = seed();
    let (view, _target, pin) = pin_only_target(&lib, &id);
    let (host, cx) = visual(cx, &lib, &id);
    let first = host.read_with(cx, |h, _| h.timeline.clone());
    let second = cx.update(|_, cx| {
        let host = BottomHost {
            workspace: host.read(cx)._workspace.downgrade(),
            library: Some(lib.clone()),
            book_id: id.clone(),
            book: Rc::new(Book::load(&lib, &id).unwrap()),
        };
        cx.new(|_| Timeline::new(&host))
    });
    first.update(cx, |t, cx| {
        t.edit_pin(
            pin.clone(),
            PinEdit::Label("Synthetic independent rename".into()),
            cx,
        )
    });
    wait(cx, |_| {
        lib.observe(&format!("book:{id}")).unwrap().value["timeline_views"][&view.id]["pins"][&pin]
            ["label"]
            == "Synthetic independent rename"
    });
    // The second control still has its earlier UI snapshot.
    second.update(cx, |t, cx| {
        t.edit_pin(pin.clone(), PinEdit::Color(Some("#456789".into())), cx)
    });
    wait(cx, |_| {
        lib.observe(&format!("book:{id}")).unwrap().value["timeline_views"][&view.id]["pins"][&pin]
            ["color"]
            == "#456789"
    });
    call(
        &lib,
        "timeline_view.place",
        json!({"book":id,"view":view.id,"entry":view.placements[0].entry,"at":42.,"span":9.}),
    );
    // Off the card it was put on (`VIEW-LANE-CARDS-APART`).
    let (landed, _) = placed(&lib, &id, &view.placements[0].entry).unwrap();
    // Moving a lane up or down writes where the entry lives in the level the
    // view binds, not the view itself (2026-12-04 作者定：视图绑一个层级), so a
    // control whose view snapshot is behind the outside placement moves it all
    // the same: the stale view data is not what this write replaces. Before
    // 12-04 this was `timeline_view.move_lane`, whose record the outside
    // placement had changed, so it was refused and only went through after a
    // refresh.
    first.update(cx, |t, cx| t.reorder_lane(view.lanes[0].clone(), 1, cx));
    wait(cx, |_| {
        call(&lib, "timeline_view.list", json!({"book":id}))[0]["lanes"][0] == view.lanes[1]
    });
    let raw = lib.observe(&format!("book:{id}")).unwrap().value["timeline_views"][&view.id].clone();
    assert_eq!(raw["pins"][&pin]["label"], "Synthetic independent rename");
    assert_eq!(raw["pins"][&pin]["color"], "#456789");
    assert_eq!(raw["placements"][&view.placements[0].entry]["at"], landed);
    assert_eq!(raw["placements"][&view.placements[0].entry]["span"], 9.);
}

#[gpui::test]
fn local_rebinding_keeps_memberships_pins_and_other_views_and_takes_off_the_old_places(
    cx: &mut TestAppContext,
) {
    let (_dir, lib, id) = seed();
    let b = Book::load(&lib, &id).unwrap();
    let view = b.v3().unwrap().timeline_views[0].clone();
    let level = view.level.clone().expect("the seeded view binds a level");
    let member = view.placements[0].entry.clone();
    let first = view.lanes[0].clone();
    let backup = view.lanes[1].clone();
    call(
        &lib,
        "membership.add",
        json!({"book":id,"host":backup,"member":member}),
    );
    // Another view binding the same level, with its own place for `member`.
    call(
        &lib,
        "timeline_view.put",
        json!({"book":id,"view":{"id":"synthetic-other-view","name":"Synthetic independent view","level":level,"placements":[{"entry":member,"at":99.,"span":8.}]}}),
    );
    // A level of its own to bind instead (2026-12-04 作者定：视图绑一个层级).
    let home2 = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": null, "title": "另一层", "template": "tpl-group"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": home2, "title": "甲线", "template": "tpl-storyline"}),
    );
    call(&lib, "entry.trash", json!({"book":id,"id":backup}));
    let before = lib.observe(&format!("book:{id}")).unwrap().value;
    let (host, cx) = visual(cx, &lib, &id);
    let t = host.read_with(cx, |h, _| h.timeline.clone());
    t.update(cx, |t, cx| t.select(view.id.clone(), cx));
    call(
        &lib,
        "timeline_view.set_level",
        json!({"book":id,"view":view.id,"level":home2}),
    );
    refresh(&host, &lib, &id, cx);
    let after = lib.observe(&format!("book:{id}")).unwrap().value;
    assert_eq!(after["memberships"], before["memberships"]);
    assert_eq!(
        after["timeline_views"]["synthetic-other-view"],
        before["timeline_views"]["synthetic-other-view"]
    );
    assert_eq!(
        after["timeline_views"][&view.id]["pins"],
        before["timeline_views"][&view.id]["pins"]
    );
    // The place only the old lanes gave is off; `first` and `backup` keep
    // living where they did.
    assert!(
        after["timeline_views"][&view.id]["placements"]
            .get(&member)
            .is_none()
    );
    for lane in [&first, &backup] {
        assert_eq!(after["entries"][lane], before["entries"][lane]);
    }

    // Bound back: what is hung on those lanes is placed again, at the end
    // of the scale.
    call(
        &lib,
        "timeline_view.set_level",
        json!({"book":id,"view":view.id,"level":level}),
    );
    refresh(&host, &lib, &id, cx);
    assert!(
        lib.observe(&format!("book:{id}")).unwrap().value["timeline_views"][&view.id]["placements"]
            .get(&member)
            .is_some()
    );
    call(&lib, "entry.restore", json!({"book":id,"id":backup}));
    let shown = call(&lib, "timeline_view.list", json!({"book":id}));
    assert!(
        shown
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["id"] == view.id)
            .unwrap()["placements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["entry"] == member)
    );
}

/// 2026-12-04 作者定：幕变成标尺钉 — an act is no longer a lane of its own:
/// the ruler takes a 标尺钉 with a length. Pressing the ruler and pulling
/// sideways draws one; pins over one another stack into rows and the ruler
/// grows a row taller for each; either end of a stretch resizes it; a pull
/// too short to see makes none. A card on a lane keeps its own length, from
/// the default width to one pulled by its handle.
#[gpui::test]
fn the_ruler_takes_stretched_pins_that_stack_and_resize_and_a_card_keeps_its_length(
    cx: &mut TestAppContext,
) {
    use gpui::{Modifiers, MouseButton, point, px};
    let (_dir, lib, id) = seed();
    let initial = Book::load(&lib, &id).unwrap();
    let b0 = initial.v3().unwrap();
    let view0 = b0.timeline_views[0].clone();
    let storyline0 = view0.lanes[0].clone();
    let source = b0
        .entries
        .iter()
        .find(|e| {
            e.template.as_deref() == Some(TPL_IDEA)
                && !view0.placements.iter().any(|p| p.entry == e.id)
        })
        .unwrap_or_else(|| {
            b0.entries
                .iter()
                .find(|e| e.template.as_deref() == Some(TPL_IDEA))
                .unwrap()
        })
        .clone();
    assert!(!view0.placements.iter().any(|p| p.entry == source.id));

    let (host, cx) = visual(cx, &lib, &id);
    let ws = host.read_with(cx, |h, _| h._workspace.clone());
    wait(cx, |cx| ws.read_with(cx, |ws, _| ws.book.v3().is_some()));
    refresh(&host, &lib, &id, cx);
    let t = host.read_with(cx, |h, _| h.timeline.clone());
    // The bar starts at 100 px between two ruler ticks (2026-12-04), so a
    // pulled length is told from the default one by its width below.
    assert_eq!(t.read_with(cx, |t, _| t.scale().step), 100.);

    let pins = |lib: &Library| -> Vec<Value> {
        call(lib, "timeline_view.list", json!({"book":id}))[0]["pins"]
            .as_array()
            .unwrap()
            .clone()
    };
    let stretched = |lib: &Library| -> Vec<Value> {
        pins(lib)
            .into_iter()
            .filter(|p| p["span"].as_f64().is_some_and(|s| s > 0.0))
            .collect()
    };
    assert!(stretched(&lib).is_empty(), "the seed has only point pins");

    // 1. Pulling sideways on the bare ruler does not create a span pin (2026-12-09:
    //    ruler pins are single-point pins only).
    let before = pins(&lib).len();
    let pull = |cx: &mut VisualTestContext, from_x: f32, by: f32| {
        let ruler = cx.debug_bounds("v3-time-ruler").unwrap();
        let from = point(ruler.left() + px(from_x), ruler.center().y);
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(
            from + point(px(by / 2.0), px(0.)),
            MouseButton::Left,
            Modifiers::none(),
        );
        frame(cx);
        let to = from + point(px(by), px(0.));
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
        frame(cx);
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
        frame(cx);
    };
    pull(cx, 120.0, 150.0);
    assert_eq!(pins(&lib).len(), before, "pulling bare ruler makes no pin");
    assert!(stretched(&lib).is_empty());

    // 2. Adding a point pin and dragging it moves that pin without creating a new one.
    let ruler_h =
        |cx: &mut VisualTestContext| cx.debug_bounds("v3-time-ruler").unwrap().size.height;
    let one_row = ruler_h(cx);
    t.update(cx, |t, cx| {
        t.put_pin(
            dr_workspace::commands::v3::types::TimelinePin {
                id: "pin-drag-a".into(),
                at: 6.0,
                span: None,
                label: "第一幕".into(),
                color: None,
                row: None,
                entry: None,
            },
            cx,
        );
    });
    wait(cx, |_| pins(&lib).iter().any(|p| p["id"] == "pin-drag-a"));
    refresh(&host, &lib, &id, cx);
    wait(cx, |cx| cx.debug_bounds("v3-pin-pin-drag-a").is_some());
    let count_after_add = pins(&lib).len();
    let pin_box = cx.debug_bounds("v3-pin-pin-drag-a").unwrap();
    let pin_at = pin_box.center();
    let dest = pin_at + point(px(100.0), px(0.0));
    cx.simulate_mouse_down(pin_at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        pin_at + point(px(8.0), px(0.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    frame(cx);
    let ghost = cx
        .debug_bounds("v3-pin-drag-ghost")
        .expect("pin drag preview renders");
    assert!(
        (ghost.size.height - pin_box.size.height).abs() < px(1.0),
        "pin drag preview matches pill height: ghost={ghost:?} pin={pin_box:?}"
    );
    cx.simulate_mouse_move(dest, MouseButton::Left, Modifiers::none());
    frame(cx);
    cx.simulate_mouse_up(dest, MouseButton::Left, Modifiers::none());
    frame(cx);
    wait(cx, |_| {
        pins(&lib)
            .iter()
            .any(|p| p["id"] == "pin-drag-a" && p["at"].as_f64().is_some_and(|a| a > 9.0))
    });
    assert_eq!(
        pins(&lib).len(),
        count_after_add,
        "dragging a pin moves it instead of adding another"
    );
    assert_eq!(
        ruler_h(cx),
        one_row,
        "dragging horizontally never adds a ruler layer"
    );

    let moved_at = pins(&lib).iter().find(|p| p["id"] == "pin-drag-a").unwrap()["at"]
        .as_f64()
        .unwrap();
    t.update(cx, |t, cx| {
        t.put_pin(
            dr_workspace::commands::v3::types::TimelinePin {
                id: "pin-drag-b".into(),
                at: moved_at + 1.0,
                span: None,
                label: "第二幕".into(),
                color: None,
                row: None,
                entry: None,
            },
            cx,
        );
    });
    wait(cx, |_| pins(&lib).iter().any(|p| p["id"] == "pin-drag-b"));
    refresh(&host, &lib, &id, cx);
    wait(cx, |cx| cx.debug_bounds("v3-pin-pin-drag-b").is_some());
    assert_eq!(
        ruler_h(cx),
        one_row,
        "nearby pins do not auto-stack or grow the ruler"
    );
    let a = cx.debug_bounds("v3-pin-pin-drag-a").unwrap();
    let b = cx.debug_bounds("v3-pin-pin-drag-b").unwrap();
    assert!(
        (a.top() - b.top()).abs() < px(1.0),
        "both pins remain on layer 0: {a:?} {b:?}"
    );

    let add_layer_pt = cx
        .debug_bounds("v3-add-ruler-layer")
        .expect("ruler layer `+` button")
        .center();
    cx.simulate_click(add_layer_pt, Modifiers::none());
    frame(cx);
    let layer0 = cx.debug_bounds("v3-ruler-layer-0").unwrap();
    let layer1 = cx
        .debug_bounds("v3-ruler-layer-1")
        .expect("clicking + creates layer 1 box");
    assert!(layer1.top() > layer0.bottom(), "layer 1 sits below layer 0");
    assert!(
        (ruler_h(cx) - px(model::ruler_height(2))).abs() < px(1.0),
        "ruler grew to two layers"
    );
    assert_eq!(
        ws.read_with(cx, |ws, _| {
            ws.book_memory("timeline-v3")
                .and_then(|v| v["rulerLayers"][&view0.id].as_u64())
        }),
        Some(2),
        "explicit layer count is persisted in book memory"
    );

    let from_b = cx.debug_bounds("v3-pin-pin-drag-b").unwrap().center();
    let drop_on_layer1 = point(from_b.x + px(24.0), layer1.center().y);
    cx.simulate_mouse_down(from_b, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        from_b + point(px(8.0), px(0.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    frame(cx);
    cx.simulate_mouse_move(drop_on_layer1, MouseButton::Left, Modifiers::none());
    frame(cx);
    cx.simulate_mouse_up(drop_on_layer1, MouseButton::Left, Modifiers::none());
    frame(cx);
    wait(cx, |_| {
        pins(&lib)
            .iter()
            .any(|p| p["id"] == "pin-drag-b" && p["row"] == 1)
    });
    refresh(&host, &lib, &id, cx);
    frame(cx);
    let a = cx.debug_bounds("v3-pin-pin-drag-a").unwrap();
    let b = cx.debug_bounds("v3-pin-pin-drag-b").unwrap();
    assert!(
        b.top() > a.bottom(),
        "pin-drag-b now renders on layer 1 below layer 0: {a:?} {b:?}"
    );
    assert!(
        cx.debug_bounds("v3-remove-ruler-layer-1").is_none(),
        "non-empty layer 1 hides the remove button"
    );

    let add_layer_pt = cx.debug_bounds("v3-add-ruler-layer").unwrap().center();
    cx.simulate_click(add_layer_pt, Modifiers::none());
    frame(cx);
    assert!(cx.debug_bounds("v3-ruler-layer-2").is_some());
    let rm_pt = cx
        .debug_bounds("v3-remove-ruler-layer-2")
        .expect("empty layer 2 has a remove button")
        .center();
    cx.simulate_click(rm_pt, Modifiers::none());
    frame(cx);
    assert!(
        cx.debug_bounds("v3-ruler-layer-2").is_none(),
        "clicking remove collapses empty layer 2"
    );
    assert_eq!(ruler_h(cx), px(model::ruler_height(2)));

    // 5. A card dragged onto a lane keeps its residence and is drawn at the
    //    default length; its handle pulls it longer.
    let page = PageViewHost {
        workspace: ws.downgrade(),
        library: lib.clone(),
        book_id: id.clone(),
        book: Rc::new(Book::load(&lib, &id).unwrap()),
    };
    drag_to_lane(
        &host,
        EntryDrag::new(page, &source.id, &source.title),
        &storyline0,
        cx,
    );
    wait(cx, |_| {
        call(&lib, "membership.list", json!({"book":id}))
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["host"] == storyline0 && m["member"] == source.id)
    });
    refresh(&host, &lib, &id, cx);
    frame(cx);
    let source_after = call(&lib, "entry.get", json!({"book":id,"id":source.id}));
    assert_eq!(source_after["parent"], json!(source.parent));
    let clip_sel = Box::leak(format!("v3-clip-{storyline0}-{}", source.id).into_boxed_str());
    let clip = cx.debug_bounds(clip_sel).unwrap();
    let unit = t.read_with(cx, |t, _| t.scale().unit());
    assert!(
        (f32::from(clip.size.width) - model::DEFAULT_SPAN as f32 * unit).abs() < 2.0,
        "a card with no length of its own is drawn at the default: {clip:?}"
    );
    let handle = cx
        .debug_bounds(Box::leak(
            format!("v3-resize-{storyline0}-{}", source.id).into_boxed_str(),
        ))
        .unwrap()
        .center();
    let pulled = handle + point(px(120.), px(0.));
    cx.simulate_mouse_down(handle, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(pulled, MouseButton::Left, Modifiers::none());
    frame(cx);
    cx.simulate_mouse_up(pulled, MouseButton::Left, Modifiers::none());
    wait(cx, |_| {
        call(&lib, "timeline_view.list", json!({"book":id}))[0]["placements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["entry"] == source.id && p["span"].as_f64().is_some_and(|s| s > 2.0))
    });
    refresh(&host, &lib, &id, cx);
    frame(cx);
    assert!(cx.debug_bounds(clip_sel).unwrap().size.width > clip.size.width);
}

/// 2026-12-04 作者定：视图绑一个层级 — a lane is an entry living in the
/// level the view binds, whatever its template says about taking entries
/// from elsewhere (it used to be 「收别处的条目」 that made one). Those
/// settings still do not inherit into a child level.
#[test]
fn a_lane_is_an_entry_living_in_the_bound_level_and_accept_does_not_inherit() {
    let (_dir, lib, id) = seed();
    let initial = Book::load(&lib, &id).unwrap();
    let b0 = initial.v3().unwrap();
    let view_id = b0.timeline_views[0].id.clone();
    let level = b0.timeline_views[0]
        .level
        .clone()
        .expect("the seeded view binds a level");
    let existing_lane = b0.timeline_views[0].lanes[0].clone();

    call(
        &lib,
        "entry_template.put",
        json!({
            "book": id,
            "template": {
                "id": "custom-plain-card",
                "name": "Synthetic plain card",
                "level": false,
                "linkable": false,
                "settings": {}
            }
        }),
    );
    // 1. An entry living in the bound level is a lane even though it takes
    //    nothing from elsewhere; one living outside it is not.
    let plain = call(
        &lib,
        "entry.create",
        json!({
            "book": id,
            "parent": level,
            "title": "Synthetic plain lane",
            "template": "custom-plain-card"
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let elsewhere = call(
        &lib,
        "entry.create",
        json!({
            "book": id,
            "parent": null,
            "title": "Synthetic card at the outermost level",
            "template": "custom-plain-card"
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // 2. A child created under an `accept == true` level does NOT inherit `accept`.
    let host_folder = call(
        &lib,
        "entry.create",
        json!({
            "book": id,
            "parent": null,
            "title": "Synthetic host folder",
            "template": "custom-plain-card",
            "level": true
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    call(
        &lib,
        "entry.update",
        json!({
            "book": id,
            "id": host_folder,
            "overrides": { "accept": true }
        }),
    );
    let child_card = call(
        &lib,
        "entry.create",
        json!({
            "book": id,
            "parent": host_folder,
            "title": "Synthetic child under accept folder",
            "template": "custom-plain-card"
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let loaded = Book::load(&lib, &id).unwrap();
    let b1 = loaded.v3().unwrap();
    assert!(!b1.accepts_members(&plain));
    assert!(b1.is_lane(&plain), "it lives in the level the view binds");
    assert!(
        model::lanes(b1, &b1.timeline_views[0])
            .iter()
            .any(|l| l.id == plain)
    );
    assert!(!b1.is_lane(&elsewhere));
    assert!(!b1.accepts_members(&child_card));
    assert!(!b1.is_lane(&child_card));

    // 3. Turning `overrides.accept = false` on a lane keeps it a lane and
    //    only hides what is hung on it (`ACCEPT-OFF-HIDES-MEMBERS`).
    call(
        &lib,
        "entry.update",
        json!({
            "book": id,
            "id": existing_lane,
            "overrides": { "accept": false }
        }),
    );
    let after_off = Book::load(&lib, &id).unwrap();
    let b2 = after_off.v3().unwrap();
    assert!(b2.is_lane(&existing_lane));
    let shown = model::lanes(b2, &b2.timeline_views[0]);
    let off = shown
        .iter()
        .find(|l| l.id == existing_lane)
        .expect("a lane that takes nothing from elsewhere is still a lane");
    assert_eq!(off.members, 0);
    assert!(off.clips.is_empty());
    assert!(
        lib.observe(&format!("book:{id}")).unwrap().value["timeline_views"][&view_id]["level"]
            == json!(level)
    );
    lib.shutdown().unwrap();
}

#[gpui::test]
fn switching_off_accept_on_a_lane_hides_what_is_hung_on_it_until_switched_back_on_or_undone(
    cx: &mut TestAppContext,
) {
    let (_dir, lib, id) = seed();
    let before_book = Book::load(&lib, &id).unwrap();
    let b0 = before_book.v3().unwrap();
    let view0 = b0.timeline_views[0].clone();
    let level = view0.level.clone().expect("the seeded view binds a level");
    let lane0 = view0.lanes[0].clone();
    let lane1 = view0.lanes[1].clone();
    let shared_member = view0.placements[0].entry.clone();

    // Ensure `shared_member` belongs to both `lane0` and `lane1`, while `solo_member` belongs only to `lane0`.
    call(
        &lib,
        "membership.add",
        json!({ "book": id, "host": lane0, "member": shared_member }),
    );
    call(
        &lib,
        "membership.add",
        json!({ "book": id, "host": lane1, "member": shared_member }),
    );
    let solo_member = b0
        .entries
        .iter()
        .find(|e| {
            e.template.as_deref() == Some(TPL_IDEA)
                && !view0.placements.iter().any(|p| p.entry == e.id)
        })
        .unwrap()
        .id
        .clone();
    call(
        &lib,
        "timeline_view.place",
        json!({
            "book": id,
            "view": view0.id,
            "entry": solo_member,
            "lane": lane0,
            "at": 18.0,
            "span": 6.0
        }),
    );
    // A second view binding the same level, with its own place for
    // `solo_member` (2026-12-04 作者定：视图绑一个层级).
    call(
        &lib,
        "timeline_view.put",
        json!({
            "book": id,
            "view": {
                "id": "second-view-with-lane0",
                "name": "Synthetic second view",
                "level": level,
                "placements": [{ "entry": solo_member, "at": 7.0, "span": 3.0 }]
            }
        }),
    );

    let (host, cx) = visual(cx, &lib, &id);
    refresh(&host, &lib, &id, cx);
    let t = host.read_with(cx, |h, _| h.timeline.clone());
    let expected_lanes: Vec<(String, usize, Vec<_>)> = t.read_with(cx, |t, _| {
        t.lanes()
            .into_iter()
            .map(|l| (l.id, l.members, l.clips))
            .collect()
    });
    assert!(
        expected_lanes
            .iter()
            .any(|(l, _, clips)| { l == &lane0 && clips.iter().any(|c| c.entry == solo_member) })
    );
    let raw_before = lib.observe(&format!("book:{id}")).unwrap().value;

    // Turn off `lane0`'s `accept` (`level == false`): it stays a lane in
    // every view, what is hung on it is hidden, and the shared placement
    // stays on `lane1`.
    call(
        &lib,
        "entry.update",
        json!({ "book": id, "id": lane0, "overrides": { "accept": false } }),
    );
    refresh(&host, &lib, &id, cx);
    t.read_with(cx, |t, _| {
        let lanes = t.lanes();
        let off = lanes.iter().find(|l| l.id == lane0).expect("still a lane");
        assert!(off.clips.is_empty());
        assert!(
            !lanes
                .iter()
                .any(|l| l.clips.iter().any(|c| c.entry == solo_member))
        );
        let remaining = lanes.iter().find(|l| l.id == lane1).unwrap();
        assert!(remaining.clips.iter().any(|c| c.entry == shared_member));
    });
    t.update(cx, |t, cx| t.select("second-view-with-lane0".into(), cx));
    t.read_with(cx, |t, _| {
        let lanes = t.lanes();
        assert!(
            lanes
                .iter()
                .find(|l| l.id == lane0)
                .expect("still a lane in the other view too")
                .clips
                .is_empty()
        );
    });
    t.update(cx, |t, cx| t.select(view0.id.clone(), cx));

    let raw_while_off = lib.observe(&format!("book:{id}")).unwrap().value;
    assert_eq!(raw_while_off["memberships"], raw_before["memberships"]);
    assert_eq!(
        raw_while_off["timeline_views"],
        raw_before["timeline_views"]
    );

    // Undo `accept = false` -> view restores identically.
    lib.undo(&Actor::User).unwrap().unwrap();
    refresh(&host, &lib, &id, cx);
    let after_undo: Vec<(String, usize, Vec<_>)> = t.read_with(cx, |t, _| {
        t.lanes()
            .into_iter()
            .map(|l| (l.id, l.members, l.clips))
            .collect()
    });
    assert_eq!(after_undo, expected_lanes);

    // Turn off again, perform a local view rename while hidden, then restore `accept` via `entry.update`.
    call(
        &lib,
        "entry.update",
        json!({ "book": id, "id": lane0, "overrides": { "accept": false } }),
    );
    refresh(&host, &lib, &id, cx);
    cx.update(|w, cx| t.update(cx, |t, cx| t.rename(false, w, cx)));
    frame(cx);
    cx.simulate_input("Synthetic renamed while lane off");
    cx.simulate_keystrokes("enter");
    wait(cx, |_| {
        call(&lib, "timeline_view.list", json!({"book": id}))
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["id"] == view0.id && v["name"] == "Synthetic renamed while lane off")
    });
    call(
        &lib,
        "entry.update",
        json!({ "book": id, "id": lane0, "overrides": { "accept": null } }),
    );
    refresh(&host, &lib, &id, cx);
    let after_reopen: Vec<(String, usize, Vec<_>)> = t.read_with(cx, |t, _| {
        t.lanes()
            .into_iter()
            .map(|l| (l.id, l.members, l.clips))
            .collect()
    });
    assert_eq!(after_reopen, expected_lanes);
    t.update(cx, |t, cx| t.select("second-view-with-lane0".into(), cx));
    t.read_with(cx, |t, _| {
        let lanes = t.lanes();
        let lane = lanes.iter().find(|l| l.id == lane0).unwrap();
        assert_eq!(lane.clips.len(), lane.members);
        assert!(
            lane.clips
                .iter()
                .any(|c| c.entry == solo_member && c.at == 7.0 && c.span == Some(3.0))
        );
    });
}

/// 2026-12-04 作者定：视图绑一个层级 — new lanes are no longer picked from
/// the templates that take entries from elsewhere (there was a picker for
/// new lanes and act tracks): an entry living in the bound level is a lane
/// whatever its template, and an entry made on a lane takes that lane's own
/// default template.
#[gpui::test]
fn a_lane_gives_its_own_default_template_to_what_is_made_on_it(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let b0 = Book::load(&lib, &id).unwrap();
    let level = b0.v3().unwrap().timeline_views[0]
        .level
        .clone()
        .expect("the seeded view binds a level");
    for tpl in [
        json!({
            "id": "custom-card",
            "name": "Synthetic card",
            "level": false,
            "linkable": false,
            "settings": {}
        }),
        json!({
            "id": "custom-arc-alpha",
            "name": "Synthetic Arc Alpha",
            "level": true,
            "linkable": false,
            "settings": { "accept": true, "default_template": "custom-card" }
        }),
    ] {
        call(
            &lib,
            "entry_template.put",
            json!({ "book": id, "template": tpl }),
        );
    }
    let arc = call(
        &lib,
        "entry.create",
        json!({
            "book": id,
            "parent": level,
            "title": "Synthetic arc lane",
            "template": "custom-arc-alpha"
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let (host, cx) = visual(cx, &lib, &id);
    refresh(&host, &lib, &id, cx);
    frame(cx);
    let t = host.read_with(cx, |h, _| h.timeline.clone());
    t.read_with(cx, |t, _| {
        assert!(t.lanes().iter().any(|l| l.id == arc));
    });

    t.update(cx, |t, cx| t.create_entry_in_lane(arc.clone(), cx));
    wait(cx, |_| {
        call(&lib, "membership.list", json!({ "book": id }))
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["host"] == arc)
    });
    let member_id = call(&lib, "membership.list", json!({ "book": id }))
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["host"] == arc)
        .unwrap()["member"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        call(&lib, "entry.get", json!({ "book": id, "id": member_id }))["template"],
        "custom-card"
    );

    // TRL-015: one made where the author double-clicked is there from its
    // first commit, those it lands on give way, and one undo takes it back.
    let on_lane = || -> Vec<String> {
        let all = call(&lib, "membership.list", json!({ "book": id }));
        let mine = all.as_array().unwrap().iter().filter(|m| m["host"] == arc);
        mine.map(|m| m["member"].as_str().unwrap().to_owned())
            .collect()
    };
    refresh(&host, &lib, &id, cx);
    frame(cx);
    let first = placed(&lib, &id, &member_id).unwrap();
    t.update(cx, |t, cx| {
        t.create_entry_in_lane_at(arc.clone(), Some(first.0), cx)
    });
    wait(cx, |_| on_lane().len() == 2);
    let second = on_lane().into_iter().find(|m| *m != member_id).unwrap();
    assert_eq!(placed(&lib, &id, &second).unwrap().0, first.0);
    assert!(placed(&lib, &id, &member_id).unwrap().0 >= first.0 + model::DEFAULT_SPAN);
    lib.undo(&Actor::User).unwrap().unwrap();
    assert_eq!(on_lane(), std::slice::from_ref(&member_id), "one step");
    assert_eq!(placed(&lib, &id, &member_id).unwrap(), first);
}

/// The placement `entry` has in the first view: where it starts and where
/// it ends (a card with no length of its own at the default length).
fn placed(lib: &Library, id: &str, entry: &str) -> Option<(f64, f64)> {
    let book = Book::load(lib, id).unwrap();
    let view = book.v3().unwrap().timeline_views[0].clone();
    view.placements
        .iter()
        .find(|p| p.entry == entry)
        .map(|p| (p.at, p.at + p.span.unwrap_or(model::DEFAULT_SPAN)))
}

/// A press and a pull of `by` px sideways from `from`, let go there.
fn pull_from(cx: &mut VisualTestContext, from: gpui::Point<gpui::Pixels>, by: f32) {
    use gpui::{Modifiers, MouseButton, point, px};
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        from + point(px(by / 2.0), px(0.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    frame(cx);
    let to = from + point(px(by), px(0.));
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    frame(cx);
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    frame(cx);
}

/// 2026-12-06, the author: 「底栏里面的node左侧不能resize了，补回去。」 A
/// card on a lane is pulled longer or shorter from its left edge as from
/// its right: the left edge moves its start and keeps its end. Before, only
/// the right edge had a handle (`v3-resize-…`); the left one did not exist.
#[gpui::test]
fn a_card_resizes_from_its_left_edge_as_from_its_right(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let b0 = Book::load(&lib, &id).unwrap();
    let view0 = b0.v3().unwrap().timeline_views[0].clone();
    let storyline0 = view0.lanes[0].clone();
    let source = b0
        .v3()
        .unwrap()
        .entries
        .iter()
        .find(|e| {
            e.template.as_deref() == Some(TPL_IDEA)
                && !view0.placements.iter().any(|p| p.entry == e.id)
        })
        .unwrap()
        .clone();
    let (host, cx) = visual(cx, &lib, &id);
    let ws = host.read_with(cx, |h, _| h._workspace.clone());
    wait(cx, |cx| ws.read_with(cx, |ws, _| ws.book.v3().is_some()));
    refresh(&host, &lib, &id, cx);
    let t = host.read_with(cx, |h, _| h.timeline.clone());
    let page = PageViewHost {
        workspace: ws.downgrade(),
        library: lib.clone(),
        book_id: id.clone(),
        book: Rc::new(Book::load(&lib, &id).unwrap()),
    };
    drag_to_lane(
        &host,
        EntryDrag::new(page, &source.id, &source.title),
        &storyline0,
        cx,
    );
    wait(cx, |_| placed(&lib, &id, &source.id).is_some());
    refresh(&host, &lib, &id, cx);
    frame(cx);
    let (at, end) = placed(&lib, &id, &source.id).unwrap();
    let unit = f64::from(t.read_with(cx, |t, _| t.scale().unit()));
    let clip_sel = Box::leak(format!("v3-clip-{storyline0}-{}", source.id).into_boxed_str());
    let start_sel =
        Box::leak(format!("v3-resize-start-{storyline0}-{}", source.id).into_boxed_str());
    let clip = cx.debug_bounds(clip_sel).unwrap();
    let left = cx
        .debug_bounds(start_sel)
        .expect("a handle on the card's left edge");
    let right = cx
        .debug_bounds(Box::leak(
            format!("v3-resize-{storyline0}-{}", source.id).into_boxed_str(),
        ))
        .expect("the handle on its right edge");
    assert!(
        (left.left() - clip.left()).abs() < gpui::px(4.0)
            && (right.right() - clip.right()).abs() < gpui::px(4.0),
        "one handle at each edge: {left:?} {right:?} on {clip:?}"
    );

    // TRL-017: a press on a handle writes nothing, and from there the arrows
    // move that edge.
    let placement = || {
        let views = call(&lib, "timeline_view.list", json!({"book":id}));
        let placed = views[0]["placements"].as_array().unwrap();
        let mine = placed.iter().find(|p| p["entry"] == source.id.as_str());
        mine.unwrap().clone()
    };
    let untouched = placement();
    cx.simulate_click(right.center(), gpui::Modifiers::none());
    frame(cx);
    assert_eq!(placement(), untouched, "a press alone changes nothing");
    cx.simulate_keystrokes("right");
    wait(cx, |_| {
        placed(&lib, &id, &source.id).is_some_and(|(_, e)| (e - end - 0.5).abs() < 1e-6)
    });
    refresh(&host, &lib, &id, cx);
    frame(cx);
    cx.simulate_keystrokes("left");
    wait(cx, |_| {
        placed(&lib, &id, &source.id).is_some_and(|(_, e)| (e - end).abs() < 1e-6)
    });
    refresh(&host, &lib, &id, cx);
    frame(cx);

    // Pulled left, short of the card before it: it starts earlier and still
    // ends where it ended.
    pull_from(cx, left.center(), -30.0);
    wait(cx, |_| {
        placed(&lib, &id, &source.id).is_some_and(|(a, _)| a < at - 1.0)
    });
    let (at2, end2) = placed(&lib, &id, &source.id).unwrap();
    assert!(
        (at - at2 - 30.0 / unit).abs() < 0.01,
        "30 px earlier: {at} → {at2} at {unit} px a unit"
    );
    assert!((end2 - end).abs() < 0.01, "the end stays: {end} → {end2}");
    refresh(&host, &lib, &id, cx);
    frame(cx);
    // The edge goes as far as the pointer does, wherever on the handle it
    // was taken.
    let longer = cx.debug_bounds(clip_sel).unwrap();
    assert!(
        (longer.left() - (clip.left() - gpui::px(30.0))).abs() < gpui::px(1.0)
            && (longer.right() - clip.right()).abs() < gpui::px(1.0),
        "drawn from its new start to its old end: {clip:?} → {longer:?}"
    );

    // Pushed right past its end: it keeps its least length, its end where
    // it was.
    let left = cx.debug_bounds(start_sel).unwrap();
    pull_from(cx, left.center(), f32::from(longer.size.width) + 60.0);
    wait(cx, |_| {
        placed(&lib, &id, &source.id).is_some_and(|(a, _)| a > at2 + 1.0)
    });
    let (at3, end3) = placed(&lib, &id, &source.id).unwrap();
    assert!((end3 - end).abs() < 0.01, "the end stays: {end} → {end3}");
    assert!(
        end3 - at3 > 0.0 && end3 - at3 <= 0.25 + 1e-6,
        "no shorter than its least: {at3}..{end3}"
    );
}

/// 2026-12-06, the author: 「底栏lane开头的lane Label应该也允许左右调宽度。」
/// The lane-name column's right edge is pulled like a side column's: it
/// keeps between room for the mark and two or three characters and a width
/// that leaves the scale room beside it, and the book remembers it on this
/// device with the panel's zoom. Before, the column was 96 px, fixed.
#[gpui::test]
fn the_lane_name_column_is_pulled_wider_and_narrower_and_remembered(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (host, cx) = visual(cx, &lib, &id);
    let ws = host.read_with(cx, |h, _| h._workspace.clone());
    wait(cx, |cx| ws.read_with(cx, |ws, _| ws.book.v3().is_some()));
    refresh(&host, &lib, &id, cx);
    wait(cx, |cx| cx.debug_bounds("v3-lane-rail-edge").is_some());
    let t = host.read_with(cx, |h, _| h.timeline.clone());
    assert_eq!(t.read_with(cx, |t, _| t.rail_width()), model::RAIL);
    let edge = |cx: &mut VisualTestContext| cx.debug_bounds("v3-lane-rail-edge").unwrap();
    let ruler_left = |cx: &mut VisualTestContext| cx.debug_bounds("v3-time-ruler").unwrap().left();
    let before = ruler_left(cx);

    // Wider by 60: the scale moves over with it.
    let from = edge(cx).center();
    pull_from(cx, from, 60.0);
    assert_eq!(t.read_with(cx, |t, _| t.rail_width()), model::RAIL + 60.0);
    assert!(
        (ruler_left(cx) - before - gpui::px(60.0)).abs() < gpui::px(1.0),
        "the ruler starts where the names end"
    );
    let kept = |cx: &mut VisualTestContext| {
        ws.read_with(cx, |ws, _| {
            ws.book_memory("timeline-v3")
                .and_then(|v| v["rail"].as_f64())
        })
    };
    assert_eq!(kept(cx), Some(f64::from(model::RAIL + 60.0)));

    // Never narrower than room for the mark and a few characters.
    let from = edge(cx).center();
    pull_from(cx, from, -400.0);
    assert_eq!(t.read_with(cx, |t, _| t.rail_width()), model::RAIL_MIN);

    // Nor so wide the scale has no room.
    let from = edge(cx).center();
    pull_from(cx, from, 2000.0);
    // The panel is the window's width here.
    let panel = f32::from(cx.update(|w, _| w.viewport_size().width));
    let widest = t.read_with(cx, |t, _| t.rail_width());
    assert_eq!(
        widest,
        model::RAIL_MAX.min(panel - model::TRACKS_MIN).round(),
        "at most its widest, the scale keeping its room in a {panel} px panel"
    );
    assert_eq!(kept(cx), Some(f64::from(widest)));
}

/// 2026-12-30, the author: 「lanes 无论是头还是主体，竖着触控板Zoom就垂直放大，
/// 横着Zoom就横向放大。cmd + 滚轮永远是常规的横向，单独按滚动是竖向滚。」 The
/// height is the lanes' alone: 「不管底栏高度和幕轨道。」
#[gpui::test]
fn a_pinch_zooms_the_way_the_fingers_lie_over_names_and_lanes_alike(cx: &mut TestAppContext) {
    use gpui::{Axis, Modifiers, TouchPhase, point, px, size};
    let (_dir, lib, id) = seed();
    let (host, cx) = visual(cx, &lib, &id);
    let ws = host.read_with(cx, |h, _| h._workspace.clone());
    wait(cx, |cx| ws.read_with(cx, |ws, _| ws.book.v3().is_some()));
    refresh(&host, &lib, &id, cx);
    let lanes = Book::load(&lib, &id).unwrap().v3().unwrap().timeline_views[0]
        .lanes
        .clone();
    assert!(lanes.len() > 1);
    let named = |what: &str, i: usize| -> &'static str {
        Box::leak(format!("v3-{what}-{}", lanes[i]).into_boxed_str())
    };
    let (name, first) = (named("lane-row", 0), named("track", 0));
    wait(cx, |cx| cx.debug_bounds(first).is_some());
    let t = host.read_with(cx, |h, _| h.timeline.clone());
    let scale = |cx: &mut VisualTestContext| {
        let scale = t.read_with(cx, |t, _| t.lane_scale());
        (scale.step, scale.band)
    };
    let rest = |cx: &mut VisualTestContext| {
        let ruler = cx.debug_bounds("v3-time-ruler").unwrap();
        (
            ruler.size.height,
            t.read_with(cx, |t, _| (t.min_height(), t.rail_width())),
        )
    };
    let fingers = Rc::new(std::cell::Cell::new(None));
    let lie = fingers.clone();
    cx.update(|_, cx| dr_ui::trackpad::set_pinch_axis(cx, move || lie.get()));
    let others = rest(cx);

    for over in [name, first] {
        let at = cx.debug_bounds(over).unwrap().origin + point(px(40.), px(10.));
        let pinch = |cx: &mut VisualTestContext, axis, by: f32, modifiers| {
            fingers.set(axis);
            for (phase, delta) in [
                (TouchPhase::Started, by),
                (TouchPhase::Moved, by),
                (TouchPhase::Ended, 0.0),
            ] {
                cx.simulate_event(gpui::PinchEvent {
                    position: at,
                    delta,
                    modifiers,
                    phase,
                });
                // They turn a little under way: it stays what it began as.
                fingers.set(Some(Axis::Horizontal));
            }
            frame(cx);
        };
        let (step, band) = scale(cx);
        pinch(cx, Some(Axis::Vertical), 0.2, Modifiers::none());
        let (now, tall) = scale(cx);
        assert_eq!(now, step, "{over}: no wider");
        assert!((tall - band * 1.44).abs() < 0.01, "{over}: {band} {tall}");
        assert_eq!(
            f32::from(cx.debug_bounds(first).unwrap().size.height),
            tall.round()
        );
        assert_eq!(
            cx.debug_bounds(named("lane-row", 1)).unwrap().top(),
            cx.debug_bounds(named("track", 1)).unwrap().top(),
            "a name stays beside its lane"
        );
        pinch(cx, Some(Axis::Vertical), -0.2, Modifiers::none());
        assert!(scale(cx).1 < tall);

        // Side by side, or where the system does not say; a key held changes
        // nothing.
        for axis in [Some(Axis::Horizontal), None] {
            for modifiers in [Modifiers::none(), Modifiers::alt(), Modifiers::shift()] {
                let (step, band) = scale(cx);
                pinch(cx, axis, 0.05, modifiers);
                let (wide, now) = scale(cx);
                assert!(wide > step, "{over}: {axis:?}");
                assert_eq!(now, band, "{over}: no taller");
                pinch(cx, axis, -0.05, modifiers); // clear of the most
            }
        }
        assert_eq!(rest(cx), others, "the ruler and the panel stay as they are");

        // ⌘ and the wheel: sideways, always, whatever else is held.
        for more in [Modifiers::none(), Modifiers::alt(), Modifiers::shift()] {
            let (step, band) = scale(cx);
            cx.simulate_event(gpui::ScrollEvent {
                position: at,
                delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-40.))),
                modifiers: Modifiers {
                    platform: true,
                    ..more
                },
                ..Default::default()
            });
            frame(cx);
            let (narrow, now) = scale(cx);
            assert!(narrow < step, "{over}: {more:?}");
            assert_eq!(now, band, "{over}: {more:?}");
        }
    }
    let kept = ws.read_with(cx, |ws, _| {
        ws.book_memory("timeline-v3")
            .and_then(|v| v["zoomY"].as_f64())
    });
    let now = f64::from(t.read_with(cx, |t, _| t.zoom_y()));
    assert!(
        kept.is_some_and(|y| (y - now).abs() < 1e-3),
        "{kept:?} {now}"
    );

    // The wheel alone goes up and down, over either, the lanes taller than
    // their room.
    cx.simulate_resize(size(px(1280.), px(180.)));
    frame(cx);
    fingers.set(Some(Axis::Vertical));
    let at = cx.debug_bounds(first).unwrap().origin + point(px(40.), px(1.));
    cx.simulate_event(gpui::PinchEvent {
        position: at,
        delta: 3.0,
        phase: TouchPhase::Started,
        ..Default::default()
    });
    frame(cx);
    assert_eq!(scale(cx).1, model::BAND_RANGE.1);
    for over in [name, first] {
        let at = cx.debug_bounds(over).unwrap().origin + point(px(40.), px(10.));
        let (was, before) = (scale(cx), cx.debug_bounds(over).unwrap().origin);
        for (by, gone) in [(-10.0, -10.0), (10.0, 0.0)] {
            cx.simulate_event(gpui::ScrollEvent {
                position: at,
                delta: gpui::ScrollDelta::Pixels(point(px(0.), px(by))),
                ..Default::default()
            });
            frame(cx);
            let moved = cx.debug_bounds(over).unwrap().origin - before;
            assert_eq!((moved.x, moved.y), (px(0.), px(gone)), "{over}");
        }
        assert_eq!(scale(cx), was);
    }
}

/// 2026-12-30, the author: 「底栏的幕轨道好像也没加pin的地方。」 A pin could be
/// put by a double click alone, which nothing showed. Now a plus stands under
/// the pointer on the empty part of the ruler, and one click puts the pin
/// there; escaped before it has a name, it goes again.
#[gpui::test]
fn a_plus_stands_under_the_pointer_on_the_ruler_and_a_click_puts_a_pin(cx: &mut TestAppContext) {
    use gpui::{Modifiers, point, px};
    let (_dir, lib, id) = seed();
    let (host, cx) = visual(cx, &lib, &id);
    let ws = host.read_with(cx, |h, _| h._workspace.clone());
    wait(cx, |cx| ws.read_with(cx, |ws, _| ws.book.v3().is_some()));
    refresh(&host, &lib, &id, cx);
    wait(cx, |cx| cx.debug_bounds("v3-ruler-layer-0").is_some());
    let pins = || {
        call(&lib, "timeline_view.list", json!({"book":id}))[0]["pins"]
            .as_array()
            .unwrap()
            .clone()
    };
    let before = pins();
    let band = cx.debug_bounds("v3-ruler-layer-0").unwrap();
    let drawn: Vec<_> = before
        .iter()
        .filter_map(|p| {
            let id = p["id"].as_str().unwrap();
            cx.debug_bounds(Box::leak(format!("v3-pin-{id}").into_boxed_str()))
        })
        .collect();
    // An empty place, away from every pin.
    let spot = (20..900)
        .map(|x| point(band.left() + px(x as f32), band.center().y))
        .find(|at| {
            drawn
                .iter()
                .all(|b| at.x < b.left() - px(60.) || at.x > b.right() + px(20.))
        })
        .unwrap();
    assert!(cx.debug_bounds("v3-new-pin").is_none());
    // A click with no plus there puts nothing.
    cx.simulate_click(spot, Modifiers::none());
    frame(cx);
    assert_eq!(pins(), before);

    cx.simulate_mouse_move(spot, None, Modifiers::none());
    frame(cx);
    let plus = cx.debug_bounds("v3-new-pin").expect("a plus there");
    assert!((plus.left() - spot.x).abs() < px(1.5), "{plus:?} {spot:?}");
    // Over a pin there is none.
    if let Some(pin) = drawn.first() {
        cx.simulate_mouse_move(pin.center(), None, Modifiers::none());
        frame(cx);
        assert!(cx.debug_bounds("v3-new-pin").is_none());
        cx.simulate_mouse_move(spot, None, Modifiers::none());
        frame(cx);
    }
    cx.simulate_click(spot, Modifiers::none());
    frame(cx);
    assert!(cx.debug_bounds("v3-new-pin").is_none(), "it is being named");
    cx.simulate_input("第二幕");
    cx.simulate_keystrokes("enter");
    wait(cx, |_| pins().iter().any(|p| p["label"] == "第二幕"));
    assert_eq!(pins().len(), before.len() + 1);
    refresh(&host, &lib, &id, cx);
    frame(cx);

    // Escaped, the next one leaves nothing behind.
    let next = point(spot.x, spot.y);
    let new = pins().iter().find(|p| p["label"] == "第二幕").unwrap()["id"].clone();
    let new = cx
        .debug_bounds(Box::leak(
            format!("v3-pin-{}", new.as_str().unwrap()).into_boxed_str(),
        ))
        .expect("the pin drawn");
    let next = point(new.right() + px(30.), next.y);
    cx.simulate_mouse_move(next, None, Modifiers::none());
    frame(cx);
    cx.simulate_click(next, Modifiers::none());
    frame(cx);
    wait(cx, |_| pins().len() == before.len() + 2);
    cx.simulate_keystrokes("escape");
    wait(cx, |_| pins().len() == before.len() + 1);
    // The pointer leaves the ruler: nothing stands there.
    cx.simulate_mouse_move(next, None, Modifiers::none());
    frame(cx);
    cx.simulate_mouse_move(next + point(px(0.), px(120.)), None, Modifiers::none());
    frame(cx);
    assert!(cx.debug_bounds("v3-new-pin").is_none());
}

/// X-r4c-3: a double click was how a pin was put before. Its second press
/// fell beside the name box the first had opened and took the keyboard.
#[gpui::test]
fn a_double_click_on_the_ruler_puts_one_pin_and_names_it(cx: &mut TestAppContext) {
    use gpui::{Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, point, px};
    let (_dir, lib, id) = seed();
    let (host, cx) = visual(cx, &lib, &id);
    let ws = host.read_with(cx, |h, _| h._workspace.clone());
    wait(cx, |cx| ws.read_with(cx, |ws, _| ws.book.v3().is_some()));
    refresh(&host, &lib, &id, cx);
    wait(cx, |cx| cx.debug_bounds("v3-ruler-layer-0").is_some());
    let pins = || {
        call(&lib, "timeline_view.list", json!({"book":id}))[0]["pins"]
            .as_array()
            .unwrap()
            .clone()
    };
    let before = pins().len();
    let band = cx.debug_bounds("v3-ruler-layer-0").unwrap();
    let mut spot = point(band.left() + px(20.), band.center().y);
    loop {
        cx.simulate_mouse_move(spot, None, Modifiers::none());
        frame(cx);
        if cx.debug_bounds("v3-new-pin").is_some() {
            break;
        }
        spot.x += px(20.);
        assert!(spot.x < band.right(), "an empty place on the ruler");
    }
    for click_count in [1, 2] {
        cx.simulate_event(MouseDownEvent {
            position: spot,
            modifiers: Modifiers::none(),
            button: MouseButton::Left,
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(MouseUpEvent {
            position: spot,
            modifiers: Modifiers::none(),
            button: MouseButton::Left,
            click_count,
        });
        frame(cx);
    }
    cx.simulate_input("第二幕");
    cx.simulate_keystrokes("enter");
    wait(cx, |_| pins().iter().any(|p| p["label"] == "第二幕"));
    assert_eq!(pins().len(), before + 1);
}

/// TRL-027: a pin whose entry is in Recently Deleted is renamed like any
/// other, and is bound again once the entry is back.
#[gpui::test]
fn a_pin_of_a_deleted_entry_is_edited_and_keeps_its_binding(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (host, cx) = visual(cx, &lib, &id);
    let view = call(&lib, "timeline_view.list", json!({"book":id}))[0].clone();
    let entry = view["placements"][0]["entry"].as_str().unwrap().to_owned();
    let view = view["id"].as_str().unwrap().to_owned();
    call(
        &lib,
        "timeline_view.put_pin",
        json!({"book":id,"view":view,"pin":{"id":"pin-bound","at":1.0,"label":"出场","entry":entry}}),
    );
    call(&lib, "entry.trash", json!({"book":id,"id":entry}));
    refresh(&host, &lib, &id, cx);
    let pin = |lib: &Library| {
        call(lib, "timeline_view.list", json!({"book":id}))[0]["pins"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == "pin-bound")
            .unwrap()
            .clone()
    };
    assert!(pin(&lib)["entry"].is_null());
    host.update(cx, |host, cx| {
        host.timeline.update(cx, |t, cx| {
            t.edit_pin(
                "pin-bound".into(),
                dr_view_timeline::v3::PinEdit::Label("改过名".into()),
                cx,
            )
        })
    });
    wait(cx, |_| pin(&lib)["label"] == "改过名");
    call(&lib, "entry.restore", json!({"book":id,"id":entry}));
    assert_eq!(pin(&lib)["entry"], json!(entry));
}

/// XPL-004: a pin another build or device put on the millionth layer is on
/// the last one there is; drawing every layer up to it took the machine.
#[gpui::test]
fn a_pin_on_an_impossible_layer_stands_on_the_last(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (host, cx) = visual(cx, &lib, &id);
    let view = call(&lib, "timeline_view.list", json!({"book":id}))[0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    call(
        &lib,
        "timeline_view.put_pin",
        json!({"book":id,"view":view,"pin":{"id":"pin-far-down","at":1.0,"label":"远"}}),
    );
    lib.library()
        .open_doc(&format!("book:{id}"), dr_store::OpenDoc::Existing)
        .unwrap()
        .write(dr_store::Origin::Import, move |doc| {
            doc.get_map("timeline_views")
                .ensure_mergeable_map(&view)
                .unwrap()
                .ensure_mergeable_map("pins")
                .unwrap()
                .ensure_mergeable_map("pin-far-down")
                .unwrap()
                .insert("row", 1_000_000)
                .unwrap();
        })
        .unwrap();
    refresh(&host, &lib, &id, cx);
    wait(cx, |cx| cx.debug_bounds("v3-ruler-layer-31").is_some());
    assert!(cx.debug_bounds("v3-ruler-layer-32").is_none());
    let last = cx.debug_bounds("v3-ruler-layer-31").unwrap();
    let pin = cx.debug_bounds("v3-pin-pin-far-down").unwrap();
    assert!(last.contains(&pin.center()), "{pin:?} in {last:?}");
}

#[gpui::test]
fn the_ruler_draws_layer_bands_without_tick_marks(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (host, cx) = visual(cx, &lib, &id);
    let ws = host.read_with(cx, |h, _| h._workspace.clone());
    wait(cx, |cx| ws.read_with(cx, |ws, _| ws.book.v3().is_some()));
    refresh(&host, &lib, &id, cx);
    wait(cx, |cx| cx.debug_bounds("v3-time-ruler").is_some());
    let ruler = cx.debug_bounds("v3-time-ruler").unwrap();
    let axis = cx
        .debug_bounds("v3-ruler-axis")
        .expect("the ruler's hairline");
    assert_eq!(axis.bottom(), ruler.bottom(), "along the ruler's foot");
    assert_eq!(
        axis.size.width, ruler.size.width,
        "the ruler's whole length"
    );
    assert!(axis.size.height <= gpui::px(1.0));
    let layer0 = cx
        .debug_bounds("v3-ruler-layer-0")
        .expect("default layer 0 band");
    let rail0 = cx
        .debug_bounds("v3-ruler-layer-rail-0")
        .expect("aligned rail row for layer 0");
    assert_eq!(layer0.top(), rail0.top());
    assert_eq!(layer0.size.height, rail0.size.height);
    assert!(cx.debug_bounds("v3-add-ruler-layer").is_some());
    for n in 0..40 {
        let at = model::TICK * f64::from(n);
        assert!(
            cx.debug_bounds(Box::leak(format!("v3-ruler-tick-{at}").into_boxed_str()))
                .is_none(),
            "no tick mark should be drawn at {at}"
        );
    }
    let add_pt = cx.debug_bounds("v3-add-ruler-layer").unwrap().center();
    cx.simulate_click(add_pt, gpui::Modifiers::none());
    frame(cx);
    let layer1 = cx.debug_bounds("v3-ruler-layer-1").unwrap();
    let spot = gpui::point(layer1.left() + gpui::px(140.0), layer1.center().y);
    cx.simulate_mouse_move(spot, None, gpui::Modifiers::none());
    frame(cx);
    cx.simulate_click(spot, gpui::Modifiers::none());
    frame(cx);
    wait(cx, |_| {
        call(&lib, "timeline_view.list", json!({"book":id}))[0]["pins"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["row"] == 1)
    });
}

#[gpui::test]
fn ruler_layer_rename_persists_displays_clears_undoes_and_shifts_on_remove(
    cx: &mut TestAppContext,
) {
    use gpui::{Modifiers, point, px};
    let (_dir, lib, id) = seed();
    let (host, cx) = visual(cx, &lib, &id);
    // Activate the test window so GPUI dispatches `on_blur` focus events as in a live window.
    cx.update(|window, _| window.activate_window());
    let ws = host.read_with(cx, |h, _| h._workspace.clone());
    wait(cx, |cx| ws.read_with(cx, |ws, _| ws.book.v3().is_some()));
    refresh(&host, &lib, &id, cx);
    let t = host.read_with(cx, |h, _| h.timeline.clone());
    let view_id = t.read_with(cx, |t, _| t.view().unwrap().id.clone());

    let layer_names = |lib: &Library| -> Value {
        call(lib, "timeline_view.list", json!({"book": id}))
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["id"] == view_id)
            .unwrap()["layer_names"]
            .clone()
    };

    let wait_for =
        |cx: &mut VisualTestContext, label: &str, done: &dyn Fn(&mut VisualTestContext) -> bool| {
            let until = Instant::now() + Duration::from_secs(5);
            loop {
                frame(cx);
                if done(cx) {
                    break;
                }
                assert!(
                    Instant::now() < until,
                    "ruler_layer_rename timed out at {label}: layer_names={} editor={}",
                    layer_names(&lib),
                    cx.debug_bounds("v3-timeline-editor").is_some()
                );
                std::thread::sleep(Duration::from_millis(2));
            }
        };

    // 1. Even on a 1-layer view, Layer 0's label is rendered and shows the default label.
    wait_for(cx, "step1 label0", &|cx| {
        cx.debug_bounds("v3-ruler-layer-label-0").is_some()
    });
    assert_eq!(
        t.read_with(cx, |t, cx| {
            let v = t.view().unwrap();
            assert_eq!(t.ruler_layer_count(v), 1);
            Timeline::ruler_layer_label(v, 0, cx)
        }),
        "Layer 1"
    );

    // 2. Click label 0 to start inline edit, type "Acts", press Enter -> persists & displays.
    let label0_pt = cx.debug_bounds("v3-ruler-layer-label-0").unwrap().center();
    cx.simulate_click(label0_pt, Modifiers::none());
    frame(cx);
    assert!(cx.debug_bounds("v3-timeline-editor").is_some());
    cx.simulate_input("Acts");
    cx.simulate_keystrokes("enter");
    wait_for(cx, "step2 Acts", &|_| layer_names(&lib)["0"] == "Acts");
    refresh(&host, &lib, &id, cx);
    frame(cx);
    assert_eq!(
        t.read_with(cx, |t, cx| Timeline::ruler_layer_label(
            t.view().unwrap(),
            0,
            cx
        )),
        "Acts"
    );
    assert!(cx.debug_bounds("v3-ruler-layer-label-0").is_some());

    // 3. Clearing the custom name (empty submit) restores default "Layer 1", and undo restores "Acts".
    let label0_pt = cx.debug_bounds("v3-ruler-layer-label-0").unwrap().center();
    cx.simulate_click(label0_pt, Modifiers::none());
    frame(cx);
    assert!(
        cx.debug_bounds("v3-timeline-editor").is_some(),
        "clicking label 0 again must reopen inline editor"
    );
    cx.simulate_keystrokes("backspace");
    frame(cx);
    cx.simulate_keystrokes("enter");
    frame(cx);
    wait_for(cx, "step3 clear", &|cx| {
        let names = layer_names(&lib);
        let toast = ws.read_with(cx, |ws, _| ws.toast.is_some());
        assert!(!toast, "unexpected save-failed toast; layer_names={names}");
        names.get("0").is_none()
    });
    refresh(&host, &lib, &id, cx);
    frame(cx);
    assert_eq!(
        t.read_with(cx, |t, cx| Timeline::ruler_layer_label(
            t.view().unwrap(),
            0,
            cx
        )),
        "Layer 1"
    );

    lib.undo(&Actor::User).unwrap().expect("undo layer clear");
    refresh(&host, &lib, &id, cx);
    frame(cx);
    assert_eq!(layer_names(&lib)["0"], "Acts");
    assert_eq!(
        t.read_with(cx, |t, cx| Timeline::ruler_layer_label(
            t.view().unwrap(),
            0,
            cx
        )),
        "Acts"
    );

    // 4. Add layers 1 and 2, name them via inline edit; named empty layers stay visible
    //    even on a fresh Timeline instance without book memory.
    let add_pt = cx.debug_bounds("v3-add-ruler-layer").unwrap().center();
    cx.simulate_click(add_pt, Modifiers::none());
    frame(cx);
    let add_pt = cx.debug_bounds("v3-add-ruler-layer").unwrap().center();
    cx.simulate_click(add_pt, Modifiers::none());
    frame(cx);
    assert!(cx.debug_bounds("v3-ruler-layer-label-1").is_some());
    assert!(cx.debug_bounds("v3-ruler-layer-label-2").is_some());

    let label1_pt = cx.debug_bounds("v3-ruler-layer-label-1").unwrap().center();
    cx.simulate_click(label1_pt, Modifiers::none());
    frame(cx);
    cx.simulate_input("Temp Layer");
    cx.simulate_keystrokes("enter");
    wait_for(cx, "step4 Temp Layer", &|_| {
        layer_names(&lib)["1"] == "Temp Layer"
    });
    refresh(&host, &lib, &id, cx);
    frame(cx);

    let label2_pt = cx.debug_bounds("v3-ruler-layer-label-2").unwrap().center();
    cx.simulate_click(label2_pt, Modifiers::none());
    frame(cx);
    cx.simulate_input("Milestones");
    let inside = cx.debug_bounds("v3-timeline-editor").unwrap().center();
    cx.simulate_click(inside, Modifiers::none());
    frame(cx);
    assert!(
        cx.debug_bounds("v3-timeline-editor").is_some(),
        "clicking inside the inline editor must not prematurely blur it"
    );
    // Clicking outside the inline editor blurs and commits as well.
    let outside = point(px(640.0), px(200.0));
    cx.simulate_click(outside, Modifiers::none());
    wait_for(cx, "step4 blur Milestones", &|_| {
        layer_names(&lib)["2"] == "Milestones"
    });
    refresh(&host, &lib, &id, cx);
    frame(cx);

    // A fresh Timeline with no in-memory `ruler_layers` still renders all 3 layers because layer 2 is named.
    let fresh_count = cx.update(|_, cx| {
        let fresh_host = BottomHost {
            workspace: ws.downgrade(),
            library: Some(lib.clone()),
            book_id: id.clone(),
            book: Rc::new(Book::load(&lib, &id).unwrap()),
        };
        let fresh = Timeline::new(&fresh_host);
        let v = fresh.view().unwrap();
        let _ = cx;
        fresh.ruler_layer_count(v)
    });
    assert_eq!(fresh_count, 3, "named empty layer 2 keeps 3 layers visible");

    // Put a pin on layer 2, then remove empty lower layer 1 -> both pin and layer 2 name shift down to layer 1.
    call(
        &lib,
        "timeline_view.put_pin",
        json!({
            "book": id,
            "view": view_id,
            "pin": {
                "id": "shift-pin",
                "at": 10.0,
                "label": "Upper pin",
                "row": 2
            }
        }),
    );
    refresh(&host, &lib, &id, cx);
    frame(cx);
    let rm1_pt = cx
        .debug_bounds("v3-remove-ruler-layer-1")
        .expect("empty layer 1 has a remove button")
        .center();
    cx.simulate_click(rm1_pt, Modifiers::none());
    wait_for(cx, "step5 remove shift", &|_| {
        let names = layer_names(&lib);
        let pin_shifted = call(&lib, "timeline_view.list", json!({"book": id}))
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["id"] == view_id)
            .unwrap()["pins"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == "shift-pin" && p["row"] == 1);
        names["0"] == "Acts"
            && names["1"] == "Milestones"
            && names.get("2").is_none()
            && pin_shifted
    });
    refresh(&host, &lib, &id, cx);
    frame(cx);
    assert_eq!(
        t.read_with(cx, |t, cx| {
            let v = t.view().unwrap();
            (
                t.ruler_layer_count(v),
                Timeline::ruler_layer_label(v, 0, cx),
                Timeline::ruler_layer_label(v, 1, cx),
            )
        }),
        (2, "Acts".into(), "Milestones".into())
    );
}

#[gpui::test]
fn new_view_from_level_via_plus_and_actions_menus_populates_lanes_without_mutating_current_view(
    cx: &mut TestAppContext,
) {
    use dr_doc::v3::novel::TPL_STORYLINE;
    use gpui::{Modifiers, px, size};
    let (_dir, lib, id) = seed();
    let initial = Book::load(&lib, &id).unwrap();
    let b0 = initial.v3().unwrap();
    let orig_view = b0.timeline_views[0].clone();
    let manuscript = b0
        .entries
        .iter()
        .find(|e| e.template.as_deref() == Some("tpl-manuscript") && e.parent.is_none())
        .unwrap()
        .id
        .clone();

    // Create a custom level with two lanes:
    // - `lane_a`: `level == true`, `accept == false`, two direct subordinate entries `a1`, `a2`
    // - `lane_b`: `level == true`, `accept == true`, one direct subordinate entry `b1`, plus one hung entry `hung_m`
    let tracks_level = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": null, "template": "tpl-group", "title": "Tracks Level", "level": true}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    // Place `tracks_level` at the top of the tree so it sits within the
    // visible 360 px viewport of the scrollable level picker without scrolling.
    call(
        &lib,
        "entry.move",
        json!({"book": id, "id": tracks_level, "parent": null, "index": 0}),
    );
    let lane_a = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": tracks_level, "template": "tpl-group", "title": "Lane Alpha", "level": true}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let lane_b = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": tracks_level, "template": TPL_STORYLINE, "title": "Lane Beta", "level": true}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let a1 = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": lane_a, "template": TPL_CHAPTER, "title": "Alpha One"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let a2 = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": lane_a, "template": TPL_CHAPTER, "title": "Alpha Two"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let b1 = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": lane_b, "template": TPL_CHAPTER, "title": "Beta One"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let hung_m = call(
        &lib,
        "entry.create",
        json!({"book": id, "parent": manuscript, "template": TPL_CHAPTER, "title": "Beta Hung"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    call(
        &lib,
        "membership.add",
        json!({"book": id, "host": lane_b, "member": hung_m}),
    );

    let orig_view_before = call(&lib, "timeline_view.list", json!({"book": id}))
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"] == orig_view.id)
        .unwrap()
        .clone();

    let (host, cx) = visual(cx, &lib, &id);
    cx.simulate_resize(size(px(1280.0), px(720.0)));
    let ws = host.read_with(cx, |h, _| h._workspace.clone());
    wait(cx, |cx| ws.read_with(cx, |ws, _| ws.book.v3().is_some()));
    refresh(&host, &lib, &id, cx);
    frame(cx);
    let t = host.read_with(cx, |h, _| h.timeline.clone());

    // 1. Click `+` (`v3-timeline-new`) -> dropdown opens with New blank view & New view from level…
    let plus_pt = cx
        .debug_bounds("v3-timeline-new")
        .expect("+ button drawn")
        .center();
    cx.simulate_click(plus_pt, Modifiers::none());
    frame(cx);
    assert!(
        cx.debug_bounds("v3-new-blank-view").is_some(),
        "+ dropdown offers New blank view"
    );
    let from_level_pt = cx
        .debug_bounds("v3-new-view-from-lanes")
        .expect("+ dropdown offers New view from level…")
        .center();
    cx.simulate_click(from_level_pt, Modifiers::none());
    frame(cx);

    let level_item_sel: &'static str =
        Box::leak(format!("v3-new-view-level-{tracks_level}").into_boxed_str());
    let level_pt = cx
        .debug_bounds(level_item_sel)
        .expect("level picker lists Tracks Level")
        .center();
    cx.simulate_click(level_pt, Modifiers::none());

    wait(cx, |_| {
        call(&lib, "timeline_view.list", json!({"book": id}))
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["level"] == tracks_level)
    });
    refresh(&host, &lib, &id, cx);
    frame(cx);

    let views_after_plus = call(&lib, "timeline_view.list", json!({"book": id}));
    let views_arr = views_after_plus.as_array().unwrap();
    let orig_after = views_arr.iter().find(|v| v["id"] == orig_view.id).unwrap();
    assert_eq!(
        orig_after, &orig_view_before,
        "original view must remain completely untouched"
    );
    let new_view = views_arr
        .iter()
        .find(|v| v["level"] == tracks_level)
        .expect("new view bound to Tracks Level");
    let new_view_id = new_view["id"].as_str().unwrap().to_owned();
    assert_eq!(new_view["name"], "Tracks Level");
    assert_eq!(new_view["lanes"], json!([lane_a, lane_b]));
    let placed_entries: Vec<&str> = new_view["placements"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["entry"].as_str().unwrap())
        .collect();
    assert_eq!(
        placed_entries,
        vec![a1.as_str(), a2.as_str(), b1.as_str(), hung_m.as_str()]
    );
    // Direct subordinates were hung onto `lane_a` (`accept` turned on automatically).
    assert_eq!(
        call(&lib, "entry.get", json!({"book": id, "id": lane_a}))["below"]["settings"]["accept"],
        true
    );
    // Selection switched immediately to the newly created view with populated clips.
    wait(cx, |cx| {
        t.read_with(cx, |t, _| t.view().is_some_and(|v| v.id == new_view_id))
    });
    t.read_with(cx, |t, _| {
        let lanes = t.lanes();
        assert_eq!(lanes.len(), 2);
        assert_eq!(lanes[0].id, lane_a);
        assert_eq!(lanes[0].clips.len(), 2);
        assert_eq!(lanes[1].id, lane_b);
        assert_eq!(lanes[1].clips.len(), 2);
    });

    // 2. `⋯` (`ViewActions`) menu replaces `Lanes from` with `New view from level…`.
    let actions_pt = cx
        .debug_bounds("v3-timeline-view-actions")
        .expect("view actions button drawn")
        .center();
    cx.simulate_click(actions_pt, Modifiers::none());
    frame(cx);
    assert!(
        cx.debug_bounds("v3-view-lane-level").is_none(),
        "Lanes from must be removed from ViewActions menu"
    );
    let actions_from_level = cx
        .debug_bounds("v3-view-new-from-lanes")
        .expect("ViewActions menu exposes New view from level…")
        .center();
    cx.simulate_click(actions_from_level, Modifiers::none());
    frame(cx);

    let ms_sel: &'static str =
        Box::leak(format!("v3-new-view-level-{manuscript}").into_boxed_str());
    let ms_pt = cx
        .debug_bounds(ms_sel)
        .expect("level picker lists Manuscript")
        .center();
    cx.simulate_click(ms_pt, Modifiers::none());
    wait(cx, |_| {
        call(&lib, "timeline_view.list", json!({"book": id}))
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["level"] == manuscript)
    });
    refresh(&host, &lib, &id, cx);
    frame(cx);
    let views_after_actions = call(&lib, "timeline_view.list", json!({"book": id}));
    let views_arr = views_after_actions.as_array().unwrap();
    assert_eq!(views_arr.len(), 3);
    assert_eq!(
        views_arr.iter().find(|v| v["id"] == orig_view.id).unwrap(),
        &orig_view_before,
        "original view still untouched"
    );
    assert_eq!(
        views_arr.iter().find(|v| v["id"] == new_view_id).unwrap(),
        new_view,
        "previous view still untouched"
    );
    let ms_view_id = views_arr.iter().find(|v| v["level"] == manuscript).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    wait(cx, |cx| {
        t.read_with(cx, |t, _| t.view().is_some_and(|v| v.id == ms_view_id))
    });

    // 3. `+` -> `New blank view` starts inline blank view creation cleanly.
    let plus_pt = cx.debug_bounds("v3-timeline-new").unwrap().center();
    cx.simulate_click(plus_pt, Modifiers::none());
    frame(cx);
    let blank_pt = cx.debug_bounds("v3-new-blank-view").unwrap().center();
    cx.simulate_click(blank_pt, Modifiers::none());
    frame(cx);
    assert!(
        cx.debug_bounds("v3-timeline-editor").is_some(),
        "New blank view opens the inline view-name editor"
    );
    cx.simulate_input("Blank View");
    cx.simulate_keystrokes("enter");
    wait(cx, |_| {
        call(&lib, "timeline_view.list", json!({"book": id}))
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["name"] == "Blank View")
    });
}
