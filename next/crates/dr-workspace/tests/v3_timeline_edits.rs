//! Field-scoped timeline edits: renaming a view and binding it to a level
//! (「泳道来自」, 2026-12-04 作者定：视图绑一个层级) write only their own
//! fields, and their undo and redo restore only those, refusing rather than
//! erasing what someone else wrote meanwhile.
mod common;
use common::*;
use dr_workspace::{Actor, WritePreconditions, WsError};
use serde_json::{Value, json};

struct Fixture {
    e: Env,
    book: String,
    other: String,
    /// 故事线, the level both views bind.
    lines: String,
    /// Another level, with one lane, `Elsewhere`.
    second: String,
    lanes: Vec<String>,
    leaves: Vec<String>,
}
impl Fixture {
    fn new() -> Self {
        let e = env();
        let book = e.out("project.create", json!({"name":"Timeline field edits"}))["id"]
            .as_str()
            .unwrap()
            .to_string();
        let other = e.out("project.create", json!({"name":"Untouched book"}))["id"]
            .as_str()
            .unwrap()
            .to_string();
        let entries = e.out("entry.list", json!({"book":book}));
        let root = |template| {
            entries
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["template"] == template)
                .unwrap()["id"]
                .as_str()
                .unwrap()
                .to_string()
        };
        let create = |parent: &str, template, title| {
            e.out(
                "entry.create",
                json!({"book":book,"parent":parent,"template":template,"title":title}),
            )["id"]
                .as_str()
                .unwrap()
                .to_string()
        };
        let lines = root("tpl-storylines");
        let second = e.out(
            "entry.create",
            json!({"book":book,"parent":null,"template":"tpl-storylines","title":"Second level","level":true}),
        )["id"]
            .as_str()
            .unwrap()
            .to_string();
        let lanes = ["A", "B", "Hidden", "Added"]
            .into_iter()
            .map(|title| create(&lines, "tpl-storyline", title))
            .chain(std::iter::once(create(
                &second,
                "tpl-storyline",
                "Elsewhere",
            )))
            .collect::<Vec<_>>();
        let ms = root("tpl-manuscript");
        let leaves = [
            "Orphan",
            "Shared",
            "Hidden backup",
            "Hidden entry",
            "Elsewhere only",
        ]
        .into_iter()
        .map(|title| create(&ms, "tpl-chapter", title))
        .collect::<Vec<_>>();
        for (i, hosts) in [vec![0], vec![0, 1, 4], vec![0, 2], vec![0], vec![4]]
            .into_iter()
            .enumerate()
        {
            for host in hosts {
                e.call(
                    "membership.add",
                    json!({"book":book,"host":lanes[host],"member":leaves[i]}),
                );
            }
        }
        // 2 long each and named one apart, they land at 0, 2, 4 and 6
        // (`VIEW-LANE-CARDS-APART`).
        for id in ["edit-view", "other-view"] {
            e.call("timeline_view.put",json!({"book":book,"view":{"id":id,"name":"Original",
                "level":lines,
                "placements":leaves.iter().take(4).enumerate().map(|(i,id)|json!({"entry":id,"at":i,"span":2})).collect::<Vec<_>>(),
                "pins":[{"id":"bound-pin","at":2,"label":"Keep binding","entry":leaves[3]}]}}));
        }
        e.call("entry.trash", json!({"book":book,"id":lanes[2]}));
        e.call("entry.trash", json!({"book":book,"id":leaves[3]}));
        let f = Self {
            e,
            book,
            other,
            lines,
            second,
            lanes,
            leaves,
        };
        let lane = f.lanes[0].clone();
        f.edit_raw(move |v| {
            v.insert("future", json!({"unknown":[1,2,3]}).to_string())
                .unwrap();
            // A list of lanes an older build stored: not read, kept.
            v.ensure_mergeable_map("lanes")
                .unwrap()
                .ensure_mergeable_map(&lane)
                .unwrap()
                .insert("future", "lane data")
                .unwrap();
            v.ensure_mergeable_map("placements")
                .unwrap()
                .insert("future-record", "unreadable but retained")
                .unwrap();
            v.ensure_mergeable_map("pins")
                .unwrap()
                .ensure_mergeable_map("bound-pin")
                .unwrap()
                .insert("future", "pin data")
                .unwrap();
        });
        f
    }
    fn raw(&self) -> Value {
        self.e
            .ws()
            .observe(&format!("book:{}", self.book))
            .unwrap()
            .value
    }
    fn edit_raw(&self, f: impl FnOnce(loro::LoroMap) + Send + 'static) {
        self.e
            .ws()
            .library()
            .open_doc(&format!("book:{}", self.book), dr_store::OpenDoc::Existing)
            .unwrap()
            .write(dr_store::Origin::Import, move |doc| {
                f(doc
                    .get_map("timeline_views")
                    .ensure_mergeable_map("edit-view")
                    .unwrap())
            })
            .unwrap();
    }
    fn call(&self, name: &str, mut args: Value) -> Value {
        args["book"] = json!(self.book);
        args["view"] = json!("edit-view");
        self.e.call(name, args)
    }
    fn undo(&self) {
        self.e.ws().undo(&Actor::User).unwrap().expect("undoable");
    }
    /// `expected` after `edit-view` binds the second level: the places only
    /// 故事线's lanes gave (`Orphan`, `Hidden backup`) go, `Shared` (also on
    /// `Elsewhere`) stays, `Hidden entry` (in Recently Deleted) is kept as
    /// stored, and `Elsewhere only` comes in at the scale's end.
    fn bound_to_second(&self, expected: &mut Value, after: &Value) {
        let view = &mut expected["timeline_views"]["edit-view"];
        view["level"] = json!(self.second);
        let placements = view["placements"].as_object_mut().unwrap();
        placements.remove(&self.leaves[0]);
        placements.remove(&self.leaves[2]);
        placements.insert(
            self.leaves[4].clone(),
            after["timeline_views"]["edit-view"]["placements"][&self.leaves[4]].clone(),
        );
        // `Shared` is at 2 and 2 long: one unit after it.
        assert_eq!(
            after["timeline_views"]["edit-view"]["placements"][&self.leaves[4]]["at"],
            5.0
        );
    }
}

#[test]
fn fields_and_their_undo_preserve_hidden_data_peer_edits_and_other_books() {
    let mut f = Fixture::new();
    let other = f.e.ws().observe(&format!("book:{}", f.other)).unwrap();
    let mut expected = f.raw();
    f.call("timeline_view.rename", json!({"name":"Renamed"}));
    expected["timeline_views"]["edit-view"]["name"] = json!("Renamed");
    assert_eq!(expected, f.raw());
    f.e.ws().call(&Actor::agent("peer",1,"pin"),"timeline_view.put_pin",json!({"book":f.book,"view":"edit-view","pin":{"id":"peer-pin","at":12,"label":"Independent"}})).unwrap();
    expected["timeline_views"]["edit-view"]["pins"]["peer-pin"] =
        f.raw()["timeline_views"]["edit-view"]["pins"]["peer-pin"].clone();
    f.undo();
    expected["timeline_views"]["edit-view"]["name"] = json!("Original");
    assert_eq!(expected, f.raw());

    let before_binding = expected.clone();
    f.call("timeline_view.set_level", json!({"level":f.second}));
    let after = f.raw();
    f.bound_to_second(&mut expected, &after);
    // The old list of lanes, the unknown placement, both pins, memberships
    // and the other view all survive unchanged.
    assert_eq!(expected, after);
    let listed = f.e.out("timeline_view.list", json!({"book":f.book}));
    let shown = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"] == "edit-view")
        .unwrap();
    assert_eq!(shown["lanes"], json!([f.lanes[4]]));
    f.undo();
    assert_eq!(before_binding, f.raw());
    f.e.ws().redo(&Actor::User).unwrap().expect("redoable");
    assert_eq!(expected, f.raw());
    f.e.reopen();
    assert_eq!(expected, f.raw());
    let after_other = f.e.ws().observe(&other.doc).unwrap();
    assert_eq!(other.version, after_other.version);
    assert_eq!(other.value, after_other.value);
}

/// Binding another level writes back the order of what is hung on a lane
/// leaving its last live view, in the same step one undo takes back
/// (`VIEW-LANE-EXIT-RESTORES-ORDER`).
#[test]
fn a_lane_leaving_its_last_view_by_a_new_binding_writes_its_order_back_in_one_undo() {
    let f = Fixture::new();
    // Only `edit-view` keeps 故事线's lanes in a view.
    f.e.call(
        "timeline_view.delete",
        json!({"book":f.book,"id":"other-view"}),
    );
    let narrative =
        f.e.out("timeline_view.list", json!({"book":f.book}))
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["id"] != "edit-view")
            .unwrap()["id"]
            .clone();
    f.e.call(
        "timeline_view.delete",
        json!({"book":f.book,"id":narrative}),
    );
    // Along `edit-view`'s scale `A` holds `Hidden backup` before `Orphan`.
    f.call("timeline_view.place", json!({"entry":f.leaves[2],"at":-3}));
    let before = f.raw();
    f.call("timeline_view.set_level", json!({"level":f.second}));
    let members = |host: &str| -> Vec<String> {
        f.e.out("entry.get", json!({"book":f.book,"id":host}))["below"]["members"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["id"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(
        members(&f.lanes[0]),
        vec![
            f.leaves[2].clone(),
            f.leaves[0].clone(),
            f.leaves[1].clone()
        ]
    );
    let pos = f.raw()["memberships"][format!("{}|{}", f.lanes[0], f.leaves[2])]["pos"].clone();
    assert!(pos.is_string(), "{pos}");
    f.undo();
    assert_eq!(before, f.raw());
}

#[test]
fn independent_concurrent_edits_both_survive_and_stale_cas_refuses() {
    let f = Fixture::new();
    let before = f.raw();
    let stale = WritePreconditions::from_observations([f
        .e
        .ws()
        .observe(&format!("book:{}", f.book))
        .unwrap()]);
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|s| {
        s.spawn(|| {
            barrier.wait();
            f.call("timeline_view.rename", json!({"name":"Concurrent rename"}));
        });
        s.spawn(|| {
            barrier.wait();
            f.e.ws()
                .call(
                    &Actor::agent("peer", 1, "bind"),
                    "timeline_view.set_level",
                    json!({"book":f.book,"view":"edit-view","level":f.second}),
                )
                .unwrap();
        });
    });
    let after = f.raw();
    let mut expected = before;
    expected["timeline_views"]["edit-view"]["name"] = json!("Concurrent rename");
    f.bound_to_second(&mut expected, &after);
    assert_eq!(expected, after);
    for (name, args) in [
        ("timeline_view.rename", json!({"name":"Old input"})),
        ("timeline_view.set_level", json!({"level":f.lines})),
    ] {
        let mut args = args;
        args["book"] = json!(f.book);
        args["view"] = json!("edit-view");
        assert!(matches!(
            f.e.ws()
                .call_guarded(&Actor::User, name, args, stale.clone()),
            Err(WsError::Conflict(_))
        ));
        assert_eq!(after, f.raw());
    }
}

#[test]
fn invalid_paths_and_bindings_refuse_without_partial_writes() {
    let f = Fixture::new();
    let at =
        f.e.ws()
            .observe(&format!("book:{}", f.book))
            .unwrap()
            .version;
    f.call("timeline_view.rename", json!({"name":"Current"}));
    let before = f.raw();
    // A field kind that is no more (a lane's position) is refused whole.
    let result=f.e.try_call("timeline_view.restore_fields",json!({"book":f.book,"view":"edit-view","at":at,"expected":f.e.ws().observe(&format!("book:{}",f.book)).unwrap().version,"fields":[{"field":"name"},{"field":"lane_position","lane":"missing-lane"}]}));
    assert!(result.is_err());
    assert_eq!(before, f.raw());
    // Only a live level can be bound.
    for level in [
        f.leaves[0].clone(),
        f.lanes[0].clone(),
        "missing-level".into(),
    ] {
        assert!(
            f.e.try_call(
                "timeline_view.set_level",
                json!({"book":f.book,"view":"edit-view","level":level})
            )
            .is_err(),
            "{level}"
        );
        assert_eq!(before, f.raw());
    }
    f.e.ws()
        .library()
        .open_doc(&format!("book:{}", f.book), dr_store::OpenDoc::Existing)
        .unwrap()
        .write(dr_store::Origin::Import, |d| {
            d.get_map("timeline_views")
                .insert("edit-view", "future view format")
                .unwrap()
        })
        .unwrap();
    let before = f.raw();
    for (name, args) in [
        (
            "timeline_view.rename",
            json!({"name":"Do not replace unknown data"}),
        ),
        ("timeline_view.set_level", json!({"level":f.second})),
    ] {
        let mut args = args;
        args["book"] = json!(f.book);
        args["view"] = json!("edit-view");
        assert!(f.e.try_call(name, args).is_err());
        assert_eq!(before, f.raw());
    }
}

/// `action` is refused, or is an undo or a redo all of which was written
/// again since: nothing is written.
fn no_change(f: &Fixture, action: impl FnOnce() -> dr_workspace::Result<serde_json::Value>) {
    let journal = || {
        let mut rows = serde_json::to_value(f.e.ws().journal(None, 100).unwrap()).unwrap();
        for row in rows.as_array_mut().unwrap() {
            // Such a step is passed over from then on.
            row["state"].take();
        }
        rows
    };
    let before = f.e.ws().observe(&format!("book:{}", f.book)).unwrap();
    let recorded = journal();
    assert!(action().map_or(true, |done| done["kept"] == json!(true)));
    let after = f.e.ws().observe(&before.doc).unwrap();
    assert_eq!(before.version, after.version);
    assert_eq!(before.value, after.value);
    assert_eq!(recorded, journal());
}

/// `raw` without the maps of a record that hold nothing: one an undo
/// emptied stays, so that what another device puts in it is not lost.
fn without_empty(raw: &Value) -> Value {
    match raw {
        Value::Object(map) => map
            .iter()
            .map(|(key, value)| (key.clone(), without_empty(value)))
            .filter(|(_, value)| value.as_object().is_none_or(|map| !map.is_empty()))
            .collect::<serde_json::Map<_, _>>()
            .into(),
        Value::Array(items) => items.iter().map(without_empty).collect(),
        value => value.clone(),
    }
}

#[test]
fn selected_field_takeovers_refuse_undo_and_redo_without_mutation() {
    for redo in [false, true] {
        for operation in ["rename", "set_level"] {
            let f = Fixture::new();
            let (args, peer_args) = match operation {
                "rename" => (json!({"name":"Renamed"}), json!({"name":"Peer name"})),
                // Undone, the view binds 故事线 again; the peer binds the
                // second level before the redo.
                "set_level" if redo => (json!({"level":f.second}), json!({"level":f.second})),
                // The peer binds 故事线 again before the undo.
                "set_level" => (json!({"level":f.second}), json!({"level":f.lines})),
                _ => unreachable!(),
            };
            f.call(&format!("timeline_view.{operation}"), args);
            if redo {
                f.undo();
            }
            let mut peer_args = peer_args;
            peer_args["book"] = json!(f.book);
            peer_args["view"] = json!("edit-view");
            f.e.ws()
                .call(
                    &Actor::agent("takeover", 1, "write"),
                    &format!("timeline_view.{operation}"),
                    peer_args,
                )
                .unwrap();
            no_change(&f, || {
                let r = if redo {
                    f.e.ws().redo(&Actor::User)
                } else {
                    f.e.ws().undo(&Actor::User)
                };
                r.map(|v| serde_json::to_value(v).unwrap())
            });
        }
    }
}

#[test]
fn binding_a_level_on_an_empty_view_undo_redo_and_reopen_agree() {
    let mut f = Fixture::new();
    f.e.call(
        "timeline_view.put",
        json!({"book":f.book,"view":{"id":"empty","name":"Empty"}}),
    );
    f.e.call(
        "timeline_view.set_level",
        json!({"book":f.book,"view":"empty","level":f.lines}),
    );
    let bound = f.raw()["timeline_views"]["empty"].clone();
    assert_eq!(bound["level"], json!(f.lines));
    // What is hung on 故事线's live lanes is placed, `A`'s first.
    for leaf in [&f.leaves[0], &f.leaves[1], &f.leaves[2]] {
        assert!(bound["placements"][leaf].is_object(), "{leaf}");
    }
    assert!(bound["placements"].get(&f.leaves[3]).is_none());
    f.undo();
    let undone = f.raw()["timeline_views"]["empty"].clone();
    assert!(undone.get("level").is_none_or(Value::is_null), "{undone}");
    assert!(
        undone["placements"]
            .as_object()
            .is_none_or(|p| p.is_empty()),
        "{undone}"
    );
    f.e.reopen();
    f.e.ws().redo(&Actor::User).unwrap().expect("redo");
    assert_eq!(f.raw()["timeline_views"]["empty"], bound);
}

fn unsupported(parent: &loro::LoroMap, key: &str, representation: &str) {
    parent.delete(key).unwrap();
    match representation {
        "text" => {
            let t = parent.ensure_mergeable_text(key).unwrap();
            t.insert(0, "memo").unwrap();
            t.mark(0..4, "bold", true).unwrap();
        }
        "list" => {
            parent
                .ensure_mergeable_movable_list(key)
                .unwrap()
                .insert(0, "memo")
                .unwrap();
        }
        "atomic-map" => parent
            .insert(
                key,
                loro::LoroValue::Map(vec![("pos".into(), "a0".into())].into()),
            )
            .unwrap(),
        "string" => parent.insert(key, "memo").unwrap(),
        "null" => parent.insert(key, loro::LoroValue::Null).unwrap(),
        _ => unreachable!(),
    }
}

#[test]
fn rich_binding_or_placement_records_refuse_before_any_write() {
    for representation in ["text", "list", "atomic-map"] {
        let f = Fixture::new();
        f.edit_raw(move |v| unsupported(&v, "level", representation));
        no_change(&f, || {
            f.e.try_call(
                "timeline_view.set_level",
                json!({"book":f.book,"view":"edit-view","level":f.second}),
            )
        });
    }
    // Every position scheduled for pruning is validated before the binding
    // changes.
    let f = Fixture::new();
    let id = f.leaves[0].clone();
    f.edit_raw(move |v| {
        let record = v
            .ensure_mergeable_map("placements")
            .unwrap()
            .ensure_mergeable_map(&id)
            .unwrap();
        unsupported(&record, "future-rich", "text");
    });
    no_change(&f, || {
        f.e.try_call(
            "timeline_view.set_level",
            json!({"book":f.book,"view":"edit-view","level":f.second}),
        )
    });
}

#[test]
fn offline_edits_to_a_pruned_placement_are_not_erased_by_undo() {
    for rich in [false, true] {
        let f = Fixture::new();
        let handle =
            f.e.ws()
                .library()
                .open_doc(&format!("book:{}", f.book), dr_store::OpenDoc::Existing)
                .unwrap();
        let peer = handle.read(|d| d.fork()).unwrap();
        let base = peer.oplog_vv();
        let key = &f.leaves[0];
        let view = || f.raw()["timeline_views"]["edit-view"].clone();
        let was = view();
        let record = peer
            .get_map("timeline_views")
            .ensure_mergeable_map("edit-view")
            .unwrap()
            .ensure_mergeable_map("placements")
            .unwrap()
            .ensure_mergeable_map(key)
            .unwrap();
        if rich {
            unsupported(&record, "peer", "text");
        } else {
            record.insert("peer", "offline edit").unwrap();
        }
        peer.commit();
        let update = peer.export(loro::ExportMode::updates(&base)).unwrap();
        f.call("timeline_view.set_level", json!({"level":f.second}));
        handle
            .write(dr_store::Origin::Import, move |d| {
                d.import(&update).unwrap();
            })
            .unwrap();
        assert!(view()["placements"][key].is_null());
        if rich {
            // What this build cannot read stops the step whole.
            f.e.ws().undo(&Actor::User).unwrap_err();
            assert_eq!(view()["level"], json!(f.second));
            continue;
        }
        // The level goes back, and with it the places nobody wrote in since.
        let undone = f.e.ws().undo(&Actor::User).unwrap().unwrap();
        assert!(undone.kept);
        assert_eq!(view()["level"], was["level"]);
        assert!(view()["placements"][key].is_null());
        for leaf in &f.leaves[1..] {
            assert_eq!(view()["placements"][leaf], was["placements"][leaf]);
        }
        // What the other device wrote is still under the place taken away.
        let held = handle.read(|d| d.fork()).unwrap();
        let record = held
            .get_map("timeline_views")
            .ensure_mergeable_map("edit-view")
            .unwrap()
            .ensure_mergeable_map("placements")
            .unwrap()
            .ensure_mergeable_map(key)
            .unwrap();
        assert!(record.get("peer").is_some());
    }
}

#[test]
fn scalar_type_and_parent_identity_takeovers_refuse_even_with_identical_deep_values() {
    for mode in ["name", "level", "parent"] {
        let f = Fixture::new();
        if mode == "name" {
            f.call("timeline_view.rename", json!({"name":"memo"}));
            let before = f.raw();
            f.edit_raw(|v| unsupported(&v, "name", "text"));
            assert_eq!(before, f.raw());
        } else if mode == "level" {
            f.call("timeline_view.set_level", json!({"level":f.second}));
            let before = f.raw();
            let level = f.second.clone();
            f.edit_raw(move |v| {
                v.delete("level").unwrap();
                let t = v.ensure_mergeable_text("level").unwrap();
                t.insert(0, &level).unwrap();
                t.mark(0..level.len(), "bold", true).unwrap();
            });
            assert_eq!(before, f.raw());
        } else {
            f.call("timeline_view.set_level", json!({"level":f.second}));
            let before = f.raw();
            f.edit_raw(|v| {
                let old = v
                    .ensure_mergeable_map("placements")
                    .unwrap()
                    .get_deep_value();
                let m = v
                    .insert_container("placements", loro::LoroMap::new())
                    .unwrap();
                let loro::LoroValue::Map(records) = old else {
                    panic!("map")
                };
                for (key, val) in records.iter() {
                    match val {
                        loro::LoroValue::Map(fields) => {
                            let r = m.ensure_mergeable_map(key).unwrap();
                            for (k, v) in fields.iter() {
                                r.insert(k, v.clone()).unwrap();
                            }
                        }
                        other => {
                            m.insert(key, other.clone()).unwrap();
                        }
                    }
                }
            });
            assert_eq!(before, f.raw());
        }
        no_change(&f, || {
            f.e.ws()
                .undo(&Actor::User)
                .map(|v| serde_json::to_value(v).unwrap())
        });
    }
}

#[test]
fn undo_name_preserves_an_independent_view_trash() {
    let f = Fixture::new();
    f.call("timeline_view.rename", json!({"name":"Renamed"}));
    f.e.ws()
        .call(
            &Actor::agent("trash", 1, "write"),
            "timeline_view.delete",
            json!({"book":f.book,"id":"edit-view"}),
        )
        .unwrap();
    let mut expected = f.raw();
    expected["timeline_views"]["edit-view"]["name"] = json!("Original");
    f.undo();
    assert_eq!(expected, f.raw());
}

#[test]
fn a_hidden_empty_parent_does_not_bypass_retained_child_preflight() {
    let f = Fixture::new();
    let entry = f.leaves[4].clone();
    f.edit_raw(move |v| {
        let placements = v.ensure_mergeable_map("placements").unwrap();
        let record = placements.ensure_mergeable_map(&entry).unwrap();
        unsupported(&record, "future", "text");
        let keys: Vec<_> = placements.keys().collect();
        for key in keys {
            placements.delete(&key).unwrap();
        }
        v.delete("placements").unwrap();
    });
    no_change(&f, || {
        f.e.try_call(
            "timeline_view.set_level",
            json!({"book":f.book,"view":"edit-view","level":f.second}),
        )
    });
}

#[test]
fn layer_name_edit_and_undo_preserve_sibling_fields() {
    let mut f = Fixture::new();
    let mut expected = f.raw();
    f.call(
        "timeline_view.set_layer_name",
        json!({"layer": 0, "name": "  Acts  "}),
    );
    expected["timeline_views"]["edit-view"]["layer_names"] = json!({"0": "Acts"});
    assert_eq!(expected, f.raw());

    f.e.ws()
        .call(
            &Actor::agent("peer", 1, "pin"),
            "timeline_view.put_pin",
            json!({"book":f.book,"view":"edit-view","pin":{"id":"peer-pin","at":9,"label":"Peer"}}),
        )
        .unwrap();
    expected["timeline_views"]["edit-view"]["pins"]["peer-pin"] =
        f.raw()["timeline_views"]["edit-view"]["pins"]["peer-pin"].clone();

    f.undo();
    expected["timeline_views"]["edit-view"]["layer_names"] = json!({});
    assert_eq!(expected, f.raw());

    f.e.ws().redo(&Actor::User).unwrap().expect("redoable");
    expected["timeline_views"]["edit-view"]["layer_names"] = json!({"0": "Acts"});
    assert_eq!(expected, f.raw());

    f.call(
        "timeline_view.set_layer_name",
        json!({"layer": 0, "name": "   "}),
    );
    expected["timeline_views"]["edit-view"]["layer_names"] = json!({});
    assert_eq!(expected, f.raw());

    f.e.reopen();
    assert_eq!(expected, f.raw());
}

#[test]
fn create_from_level_hangs_dwellers_places_members_and_undoes_atomically() {
    let f = Fixture::new();
    let group_level = f.e.out(
        "entry.create",
        json!({"book":f.book,"parent":null,"template":"tpl-storylines","title":"Tracks","level":true}),
    )["id"]
        .as_str()
        .unwrap()
        .to_string();
    let lane_a = f.e.out(
        "entry.create",
        json!({"book":f.book,"parent":group_level,"template":"tpl-chapter","title":"Lane A","level":true,"accept":false}),
    )["id"]
        .as_str()
        .unwrap()
        .to_string();
    let lane_b = f.e.out(
        "entry.create",
        json!({"book":f.book,"parent":group_level,"template":"tpl-storyline","title":"Lane B","level":true,"accept":true}),
    )["id"]
        .as_str()
        .unwrap()
        .to_string();
    let dweller_a1 = f.e.out(
        "entry.create",
        json!({"book":f.book,"parent":lane_a,"template":"tpl-chapter","title":"A1"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_string();
    let dweller_a2 = f.e.out(
        "entry.create",
        json!({"book":f.book,"parent":lane_a,"template":"tpl-chapter","title":"A2"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_string();
    let dweller_b1 = f.e.out(
        "entry.create",
        json!({"book":f.book,"parent":lane_b,"template":"tpl-chapter","title":"B1"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_string();
    f.e.call(
        "membership.add",
        json!({"book":f.book,"host":lane_b,"member":f.leaves[4]}),
    );

    let before = f.raw();
    let edit_view_before = before["timeline_views"]["edit-view"].clone();
    let created = f.e.out(
        "timeline_view.create_from_level",
        json!({"book":f.book,"level":group_level}),
    );
    let new_id = created["id"].as_str().unwrap().to_string();

    let after = f.raw();
    assert_eq!(after["timeline_views"]["edit-view"], edit_view_before);
    let listed = f.e.out("timeline_view.list", json!({"book":f.book}));
    let new_view = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"] == new_id)
        .unwrap();
    assert_eq!(new_view["name"], "Tracks");
    assert_eq!(new_view["level"], group_level);
    assert_eq!(new_view["lanes"], json!([lane_a, lane_b]));

    let placed: Vec<&str> = new_view["placements"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["entry"].as_str().unwrap())
        .collect();
    assert_eq!(
        placed,
        vec![
            dweller_a1.as_str(),
            dweller_a2.as_str(),
            dweller_b1.as_str(),
            f.leaves[4].as_str()
        ]
    );
    let lane_a_after = f.e.out("entry.get", json!({"book": f.book, "id": lane_a}));
    assert_eq!(lane_a_after["overrides"]["accept"], json!(true));

    f.undo();
    assert_eq!(without_empty(&before), without_empty(&f.raw()));
    let lane_a_undone = f.e.out("entry.get", json!({"book": f.book, "id": lane_a}));
    assert_ne!(lane_a_undone["overrides"]["accept"], json!(true));
}

#[test]
fn hide_lane_prunes_exclusive_placements_keeps_shared_and_writes_back_on_last_view() {
    let mut f = Fixture::new();
    f.e.call(
        "timeline_view.delete",
        json!({"book": f.book, "id": "other-view"}),
    );
    let narrative =
        f.e.out("timeline_view.list", json!({"book": f.book}))
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["id"] != "edit-view")
            .unwrap()["id"]
            .clone();
    f.e.call(
        "timeline_view.delete",
        json!({"book": f.book, "id": narrative}),
    );

    f.call(
        "timeline_view.place",
        json!({"entry": f.leaves[2], "at": -3}),
    );
    let before = f.raw();

    f.call(
        "timeline_view.set_lane_hidden",
        json!({"lane": f.lanes[0], "hidden": true}),
    );

    let listed = f.e.out("timeline_view.list", json!({"book": f.book}));
    let shown = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"] == "edit-view")
        .unwrap();
    assert_eq!(shown["lanes"], json!([f.lanes[1], f.lanes[3]]));
    assert_eq!(shown["hidden_lanes"], json!([f.lanes[0]]));

    let raw_after = f.raw();
    let placements = raw_after["timeline_views"]["edit-view"]["placements"]
        .as_object()
        .unwrap();
    assert!(!placements.contains_key(&f.leaves[0]));
    assert!(placements.contains_key(&f.leaves[1]));
    assert!(placements.contains_key(&f.leaves[2]));
    assert!(placements.contains_key(&f.leaves[3]));
    assert_eq!(
        placements["future-record"],
        json!("unreadable but retained")
    );
    assert_eq!(
        shown["placements"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["entry"].as_str().unwrap())
            .collect::<Vec<_>>(),
        vec![f.leaves[1].as_str()]
    );

    let members: Vec<String> =
        f.e.out("entry.get", json!({"book": f.book, "id": f.lanes[0]}))["below"]["members"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["id"].as_str().unwrap().to_owned())
            .collect();
    assert_eq!(
        members,
        vec![
            f.leaves[2].clone(),
            f.leaves[0].clone(),
            f.leaves[1].clone()
        ]
    );
    assert!(raw_after["memberships"][format!("{}|{}", f.lanes[0], f.leaves[2])]["pos"].is_string());

    f.call(
        "timeline_view.set_lane_hidden",
        json!({"lane": f.lanes[0], "hidden": true}),
    );
    assert_eq!(raw_after, f.raw());

    f.e.ws()
        .call(
            &Actor::agent("peer", 1, "pin"),
            "timeline_view.put_pin",
            json!({"book": f.book, "view": "edit-view", "pin": {"id": "peer-pin", "at": 9, "label": "Peer"}}),
        )
        .unwrap();
    let peer_pin = f.raw()["timeline_views"]["edit-view"]["pins"]["peer-pin"].clone();

    f.undo();
    let mut expected_undone = before.clone();
    expected_undone["timeline_views"]["edit-view"]["hidden_lanes"] = json!({});
    expected_undone["timeline_views"]["edit-view"]["pins"]["peer-pin"] = peer_pin.clone();
    assert_eq!(expected_undone, f.raw());
    let listed_undone = f.e.out("timeline_view.list", json!({"book": f.book}));
    let shown_undone = listed_undone
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"] == "edit-view")
        .unwrap();
    assert_eq!(
        shown_undone["lanes"],
        json!([f.lanes[0], f.lanes[1], f.lanes[3]])
    );
    assert!(shown_undone.get("hidden_lanes").is_none());

    f.e.ws().redo(&Actor::User).unwrap().expect("redoable");
    let mut expected_redone = raw_after;
    expected_redone["timeline_views"]["edit-view"]["pins"]["peer-pin"] = peer_pin;
    assert_eq!(expected_redone, f.raw());
    f.e.reopen();
    assert_eq!(expected_redone, f.raw());
}

#[test]
fn hide_lane_is_scoped_to_one_view_and_restoring_replaces_unplaced_members() {
    let f = Fixture::new();

    let before_mpos =
        f.raw()["memberships"][format!("{}|{}", f.lanes[0], f.leaves[0])]["pos"].clone();
    let other_view_before = f.raw()["timeline_views"]["other-view"].clone();
    f.call(
        "timeline_view.set_lane_hidden",
        json!({"lane": f.lanes[0], "hidden": true}),
    );

    assert_eq!(f.raw()["timeline_views"]["other-view"], other_view_before);
    assert_eq!(
        f.raw()["memberships"][format!("{}|{}", f.lanes[0], f.leaves[0])]["pos"],
        before_mpos
    );
    let mid = f.raw();
    assert!(
        mid["timeline_views"]["edit-view"]["placements"]
            .get(&f.leaves[0])
            .is_none()
    );
    assert_eq!(
        mid["timeline_views"]["edit-view"]["placements"][&f.leaves[1]]["at"],
        json!(2.0)
    );
    assert_eq!(
        mid["timeline_views"]["edit-view"]["placements"][&f.leaves[1]]["span"],
        json!(2.0)
    );

    f.call(
        "timeline_view.set_lane_hidden",
        json!({"lane": f.lanes[0], "hidden": false}),
    );
    let listed = f.e.out("timeline_view.list", json!({"book": f.book}));
    let shown = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"] == "edit-view")
        .unwrap();
    assert_eq!(shown["lanes"], json!([f.lanes[0], f.lanes[1], f.lanes[3]]));
    assert!(shown.get("hidden_lanes").is_none());
    let restored_raw = f.raw();
    let orphan_at = restored_raw["timeline_views"]["edit-view"]["placements"][&f.leaves[0]]["at"]
        .as_f64()
        .expect("Orphan placed on restore");
    assert_eq!(orphan_at, 6.0 + dr_model::v3::PLACEMENT_GAP);
    assert_eq!(
        restored_raw["timeline_views"]["edit-view"]["placements"][&f.leaves[1]]["at"],
        json!(2.0)
    );
    assert_eq!(
        restored_raw["timeline_views"]["edit-view"]["placements"][&f.leaves[2]]["at"],
        json!(4.0)
    );

    f.undo();
    assert_eq!(mid, f.raw());

    for invalid_lane in [
        f.lanes[4].as_str(),  // lives in `second`, not `lines`
        f.lanes[2].as_str(),  // trashed
        f.leaves[0].as_str(), // lives in manuscript
        "missing-lane",
    ] {
        no_change(&f, || {
            f.e.try_call(
                "timeline_view.set_lane_hidden",
                json!({"book": f.book, "view": "edit-view", "lane": invalid_lane, "hidden": true}),
            )
        });
    }

    let before_noop = f.raw();
    f.call(
        "timeline_view.set_lane_hidden",
        json!({"lane": f.lanes[1], "hidden": false}),
    );
    assert_eq!(before_noop, f.raw());
}

#[test]
fn restore_hidden_lanes_unhides_all_places_unplaced_and_undoes_in_one_step() {
    let mut f = Fixture::new();
    let manuscript =
        f.e.out("entry.list", json!({"book": f.book}))
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["template"] == "tpl-manuscript")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
    let extra_b = f.e.out(
        "entry.create",
        json!({"book": f.book, "parent": manuscript, "template": "tpl-chapter", "title": "Only B"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_string();
    f.e.call(
        "membership.add",
        json!({"book": f.book, "host": f.lanes[1], "member": extra_b}),
    );

    f.call(
        "timeline_view.set_lane_hidden",
        json!({"lane": f.lanes[0], "hidden": true}),
    );
    f.call(
        "timeline_view.set_lane_hidden",
        json!({"lane": f.lanes[1], "hidden": true}),
    );
    f.call(
        "timeline_view.set_lane_hidden",
        json!({"lane": f.lanes[3], "hidden": true}),
    );
    f.e.call("entry.trash", json!({"book": f.book, "id": f.lanes[3]}));

    let view_key = dr_workspace::RecordKey::timeline_view("edit-view");
    let stale_obs =
        f.e.ws()
            .observe_records(&format!("book:{}", f.book), std::slice::from_ref(&view_key))
            .unwrap();
    f.e.ws()
        .call(
            &Actor::agent("peer", 1, "pin"),
            "timeline_view.put_pin",
            json!({"book": f.book, "view": "edit-view", "pin": {"id": "concurrent-pin", "at": 8, "label": "Concurrent"}}),
        )
        .unwrap();
    let before_restore = f.raw();

    let stale = f.e.ws().call_guarded(
        &Actor::User,
        "timeline_view.restore_hidden_lanes",
        json!({"book": f.book, "view": "edit-view"}),
        WritePreconditions::default().with_shown(stale_obs.into_iter().map(Into::into)),
    );
    assert!(matches!(stale, Err(WsError::Conflict(_))));
    assert_eq!(before_restore, f.raw());

    let fresh_obs =
        f.e.ws()
            .observe_records(&format!("book:{}", f.book), std::slice::from_ref(&view_key))
            .unwrap();
    f.e.ws()
        .call_guarded(
            &Actor::User,
            "timeline_view.restore_hidden_lanes",
            json!({"book": f.book, "view": "edit-view"}),
            WritePreconditions::default().with_shown(fresh_obs.into_iter().map(Into::into)),
        )
        .unwrap();

    let after_restore = f.raw();
    assert_eq!(
        after_restore["timeline_views"]["edit-view"]["hidden_lanes"],
        json!({})
    );
    let listed = f.e.out("timeline_view.list", json!({"book": f.book}));
    let shown = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"] == "edit-view")
        .unwrap();
    assert_eq!(shown["lanes"], json!([f.lanes[0], f.lanes[1]]));
    assert!(shown.get("hidden_lanes").is_none());

    let placements = &after_restore["timeline_views"]["edit-view"]["placements"];
    assert_eq!(placements[&f.leaves[2]]["at"], json!(4.0));
    let scale_end = 6.0 + dr_model::v3::PLACEMENT_GAP;
    assert_eq!(placements[&f.leaves[0]]["at"], json!(scale_end));
    assert_eq!(
        placements[&f.leaves[1]]["at"],
        json!(scale_end + dr_model::v3::PLACEMENT_STEP)
    );
    assert_eq!(
        placements[&extra_b]["at"],
        json!(scale_end + dr_model::v3::PLACEMENT_STEP * 2.0)
    );

    f.call("timeline_view.restore_hidden_lanes", json!({}));
    assert_eq!(after_restore, f.raw());

    f.e.ws()
        .call(
            &Actor::agent("peer", 2, "pin"),
            "timeline_view.put_pin",
            json!({"book": f.book, "view": "edit-view", "pin": {"id": "peer-pin", "at": 9, "label": "Peer"}}),
        )
        .unwrap();
    let peer_pin = f.raw()["timeline_views"]["edit-view"]["pins"]["peer-pin"].clone();

    f.undo();
    let mut expected_undone = before_restore;
    expected_undone["timeline_views"]["edit-view"]["pins"]["peer-pin"] = peer_pin.clone();
    assert_eq!(expected_undone, f.raw());
    let listed_undone = f.e.out("timeline_view.list", json!({"book": f.book}));
    let shown_undone = listed_undone
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"] == "edit-view")
        .unwrap();
    assert_eq!(shown_undone["lanes"], json!([]));
    let mut expected_hidden = vec![f.lanes[0].clone(), f.lanes[1].clone(), f.lanes[3].clone()];
    expected_hidden.sort();
    assert_eq!(shown_undone["hidden_lanes"], json!(expected_hidden));

    f.e.ws().redo(&Actor::User).unwrap().expect("redoable");
    let mut expected_redone = after_restore;
    expected_redone["timeline_views"]["edit-view"]["pins"]["peer-pin"] = peer_pin;
    assert_eq!(expected_redone, f.raw());
    f.e.reopen();
    assert_eq!(expected_redone, f.raw());
}

#[test]
fn set_level_clears_stale_hidden_lanes_and_undo_restores_them() {
    let mut f = Fixture::new();
    f.call(
        "timeline_view.set_lane_hidden",
        json!({"lane": f.lanes[0], "hidden": true}),
    );
    f.call(
        "timeline_view.set_lane_hidden",
        json!({"lane": f.lanes[1], "hidden": true}),
    );
    let before_set_level = f.raw();
    assert_eq!(
        before_set_level["timeline_views"]["edit-view"]["hidden_lanes"],
        json!({ f.lanes[0].clone(): true, f.lanes[1].clone(): true })
    );

    f.call("timeline_view.set_level", json!({"level": f.second}));
    let after_set_level = f.raw();
    assert_eq!(
        after_set_level["timeline_views"]["edit-view"]["level"],
        json!(f.second)
    );
    assert_eq!(
        after_set_level["timeline_views"]["edit-view"]["hidden_lanes"],
        json!({})
    );
    let listed = f.e.out("timeline_view.list", json!({"book": f.book}));
    let shown = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"] == "edit-view")
        .unwrap();
    assert_eq!(shown["lanes"], json!([f.lanes[4]]));
    assert!(shown.get("hidden_lanes").is_none());

    f.undo();
    assert_eq!(before_set_level, f.raw());
    let listed_undone = f.e.out("timeline_view.list", json!({"book": f.book}));
    let shown_undone = listed_undone
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"] == "edit-view")
        .unwrap();
    assert_eq!(shown_undone["lanes"], json!([f.lanes[3]]));
    let mut expected_hidden = vec![f.lanes[0].clone(), f.lanes[1].clone()];
    expected_hidden.sort();
    assert_eq!(shown_undone["hidden_lanes"], json!(expected_hidden));

    f.e.ws().redo(&Actor::User).unwrap().expect("redoable");
    assert_eq!(after_set_level, f.raw());
    f.e.reopen();
    assert_eq!(after_set_level, f.raw());
}

#[test]
fn purging_a_hidden_lane_clears_it_from_view_hidden_lanes() {
    let f = Fixture::new();
    f.call(
        "timeline_view.set_lane_hidden",
        json!({"lane": f.lanes[3], "hidden": true}),
    );
    assert_eq!(
        f.raw()["timeline_views"]["edit-view"]["hidden_lanes"],
        json!({ f.lanes[3].clone(): true })
    );
    f.e.call("entry.trash", json!({"book": f.book, "id": f.lanes[3]}));
    let placements_before = f.raw()["timeline_views"]["edit-view"]["placements"].clone();
    f.call(
        "timeline_view.set_lane_hidden",
        json!({"lane": f.lanes[3], "hidden": false}),
    );
    assert_eq!(
        f.raw()["timeline_views"]["edit-view"]["hidden_lanes"],
        json!({})
    );
    assert_eq!(
        f.raw()["timeline_views"]["edit-view"]["placements"],
        placements_before
    );
    f.undo();
    assert_eq!(
        f.raw()["timeline_views"]["edit-view"]["hidden_lanes"],
        json!({ f.lanes[3].clone(): true })
    );
    f.e.call("entry.purge", json!({"book": f.book, "id": f.lanes[3]}));
    assert_eq!(
        f.raw()["timeline_views"]["edit-view"]["hidden_lanes"],
        json!({})
    );
    let listed = f.e.out("timeline_view.list", json!({"book": f.book}));
    let shown = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"] == "edit-view")
        .unwrap();
    assert!(shown.get("hidden_lanes").is_none());
}

#[test]
fn timeline_view_put_syncs_hidden_lanes() {
    let f = Fixture::new();
    let mut put_view =
        f.e.out("timeline_view.list", json!({"book": f.book}))
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["id"] == "other-view")
            .unwrap()
            .clone();
    put_view["hidden_lanes"] = json!([f.lanes[1]]);
    f.e.call(
        "timeline_view.put",
        json!({"book": f.book, "view": put_view}),
    );
    let listed = f.e.out("timeline_view.list", json!({"book": f.book}));
    let shown = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"] == "other-view")
        .unwrap()
        .clone();
    assert_eq!(shown["hidden_lanes"], json!([f.lanes[1]]));
    assert_eq!(shown["lanes"], json!([f.lanes[0], f.lanes[3]]));

    let mut cleared = shown;
    cleared["hidden_lanes"] = json!([]);
    f.e.call(
        "timeline_view.put",
        json!({"book": f.book, "view": cleared}),
    );
    assert_eq!(
        f.raw()["timeline_views"]["other-view"]["hidden_lanes"],
        json!({})
    );
    let after = f.e.out("timeline_view.list", json!({"book": f.book}));
    let shown_after = after
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"] == "other-view")
        .unwrap();
    assert!(shown_after.get("hidden_lanes").is_none());
    assert_eq!(
        shown_after["lanes"],
        json!([f.lanes[0], f.lanes[1], f.lanes[3]])
    );
}

/// Moving a card, a pin or a name back leaves what others did in the same
/// view since: another card, a pin of theirs, a layer's name, the view's.
#[test]
fn undoing_a_card_leaves_the_rest_of_the_view_others_changed() {
    let f = Fixture::new();
    let helper = Actor::agent("helper", 1, "timeline");
    let later = |name: &str, mut args: Value| {
        args["book"] = json!(f.book);
        args["view"] = json!("edit-view");
        f.e.ws().call(&helper, name, args).unwrap();
    };
    let view = || f.raw()["timeline_views"]["edit-view"].clone();
    let before = view()["placements"][&f.leaves[0]].clone();
    f.call(
        "timeline_view.place",
        json!({"entry": f.leaves[0], "at": 30.0, "span": 2.0}),
    );
    later(
        "timeline_view.put_pin",
        json!({"pin": {"id": "late", "at": 50.0, "label": "后来加的钉"}}),
    );
    later(
        "timeline_view.set_layer_name",
        json!({"layer": 0, "name": "昼"}),
    );
    later("timeline_view.rename", json!({"name": "后来的名字"}));
    later(
        "timeline_view.place",
        json!({"entry": f.leaves[1], "at": 60.0, "span": 2.0}),
    );
    let mut expected = view();
    expected["placements"][&f.leaves[0]] = before;
    f.undo();
    assert_eq!(view(), expected);
    f.e.ws().redo(&Actor::User).unwrap().unwrap();
    assert_eq!(view()["placements"][&f.leaves[0]]["at"], 30.0);
    assert_eq!(view()["pins"], expected["pins"]);
    assert_eq!(view()["name"], expected["name"]);

    // The pin's own step the same way.
    f.call(
        "timeline_view.put_pin",
        json!({"pin": {"id": "mine", "at": 5.0, "label": "作者的钉"}}),
    );
    later(
        "timeline_view.put_pin",
        json!({"pin": {"id": "late", "at": 51.0, "label": "又改过的钉"}}),
    );
    f.undo();
    assert!(view()["pins"].get("mine").is_none());
    assert_eq!(view()["pins"]["late"]["label"], "又改过的钉");
}

/// Taking a lane out, bringing it back and taking both back again puts its
/// cards where they were; undo goes on to the steps before.
#[test]
fn a_lane_out_and_back_is_undone_all_the_way() {
    let f = Fixture::new();
    f.call("timeline_view.rename", json!({"name": "改过的名字"}));
    let before = f.raw();
    f.call(
        "timeline_view.set_lane_hidden",
        json!({"lane": f.lanes[0], "hidden": true}),
    );
    assert!(
        f.raw()["timeline_views"]["edit-view"]["placements"]
            .get(&f.leaves[0])
            .is_none()
    );
    f.call("timeline_view.restore_hidden_lanes", json!({}));
    let back = f.raw();
    assert_ne!(
        back["timeline_views"]["edit-view"]["placements"],
        before["timeline_views"]["edit-view"]["placements"],
        "the cards came back at the end of the scale"
    );
    f.undo();
    f.undo();
    assert_eq!(without_empty(&f.raw()), without_empty(&before));
    f.undo();
    assert_eq!(f.raw()["timeline_views"]["edit-view"]["name"], "Original");
}

/// A pin taken back does not come up again with the next one.
#[test]
fn an_undone_pin_stays_gone() {
    let f = Fixture::new();
    f.e.call(
        "timeline_view.put",
        json!({"book": f.book, "view": {"id": "bare", "name": "没有钉", "level": f.lines, "placements": [], "pins": []}}),
    );
    let pin = |id: &str, label: &str| {
        f.e.call(
            "timeline_view.put_pin",
            json!({"book": f.book, "view": "bare", "pin": {"id": id, "at": 1.0, "label": label}}),
        );
    };
    pin("wrong", "写错了的钉");
    f.undo();
    pin("right", "第二枚");
    let pins = f.raw()["timeline_views"]["bare"]["pins"].clone();
    assert_eq!(
        pins.as_object().unwrap().keys().collect::<Vec<_>>(),
        ["right"]
    );
}

/// XPL-004: a number a model made up is no ruler layer, and no empty plot
/// grid has a million rows (TPL-032).
#[test]
fn counts_nobody_could_draw_are_refused() {
    let f = Fixture::new();
    let refused = |name: &str, args: Value| {
        let error = f.e.ws().call(&Actor::User, name, args).unwrap_err();
        assert!(matches!(error, WsError::Invalid(_)), "{name}: {error}");
    };
    let pin = |row: u32| json!({"book":f.book,"view":"edit-view","pin":{"id":"far","at":1.0,"label":"远","row":row}});
    refused("timeline_view.put_pin", pin(1_000_000));
    f.e.call("timeline_view.put_pin", pin(31));
    refused(
        "timeline_view.set_layer_name",
        json!({"book":f.book,"view":"edit-view","layer":4_000_000_000_u32,"name":"远"}),
    );
    // One that is stored already can be edited where it is, and moved back.
    f.edit_raw(|v| {
        v.ensure_mergeable_map("pins")
            .unwrap()
            .ensure_mergeable_map("far")
            .unwrap()
            .insert("row", 1_000_000)
            .unwrap();
    });
    let mut renamed = pin(1_000_000);
    renamed["pin"]["label"] = json!("改过");
    f.e.call("timeline_view.put_pin", renamed);
    f.e.call("timeline_view.put_pin", pin(0));

    let grid = |rows: u32| {
        json!({"book":f.book,"template":{"id":"tpl-big","name":"大表","modules":[
            {"id":"mod-grid","kind":"plot_grid","name":"情节规划","config":{"default_rows":rows,"default_cols":1}}
        ]}})
    };
    refused("entry_template.put", grid(1_000_000));
    f.e.call("entry_template.put", grid(50));
}
