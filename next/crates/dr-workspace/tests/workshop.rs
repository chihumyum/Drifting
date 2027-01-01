//! Shared template-prose replacement and concurrent merge contracts on canonical modules.
mod common;
use common::*;
use dr_workspace::Actor;
use serde_json::{Value, json};
fn paragraphs(e: &Env, b: &str) -> Value {
    let result = Value::Array(
        e.out(
            "module.read_prose",
            json!({"book":b,"owner":"tpl-character","module":"mod-prose","template":true}),
        )["paragraphs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                let mut row = json!({"text":p["text"]});
                if p["heading"].as_u64().is_some_and(|n| n > 0) {
                    row["heading"] = p["heading"].clone();
                }
                row
            })
            .collect(),
    );
    if result == json!([{"text":""}]) {
        json!([])
    } else {
        result
    }
}

#[test]
fn set_body_keeps_empty_headings_next_to_what_changed() {
    let e = env();
    let b = e.book();
    let set = |body: Value| {
        e.call(
            "module.set_prose",
            json!({"book": b, "owner":"tpl-character", "module":"mod-prose", "template":true, "paragraphs": body}),
        );
        paragraphs(&e, &b)
    };
    // Every way round: append after, insert before, replace between,
    // delete at the end, empty headings at the edges.
    // (A lone empty paragraph, heading or not, is no template.)
    for body in [
        json!([{"heading": 1, "text": ""}, {"text": "一"}]),
        json!([{"heading": 1, "text": ""}, {"text": "一"}, {"heading": 2, "text": ""}]),
        json!([{"text": "零"}, {"heading": 1, "text": ""}, {"text": "一"}, {"heading": 2, "text": ""}]),
        json!([{"text": "零"}, {"heading": 3, "text": "中"}, {"heading": 2, "text": ""}]),
        json!([{"text": "零"}]),
        json!([{"heading": 2, "text": ""}, {"text": "零"}]),
        json!([]),
        json!([{"text": "末"}]),
    ] {
        assert_eq!(set(body.clone()), body);
    }
}

/// Everything `from` has, taken over by `to`, the book before what hangs on it.
fn sync(from: &Env, to: &Env) {
    let mut docs = from.ws().library().docs(None, None).unwrap();
    docs.sort_by_key(|d| d.kind != "book");
    for d in docs {
        let Ok(copy) = from.ws().library().load_copy(&d.doc_id) else {
            continue;
        };
        let bytes = copy.export(loro::ExportMode::all_updates()).unwrap();
        let book = d.book_id.clone().unwrap_or_default();
        to.ws()
            .import_remote(&d.doc_id, Some((&d.kind, &book)), bytes, &Actor::Sync)
            .unwrap();
    }
}

#[test]
fn two_devices_changing_one_template_merge() {
    let a = env();
    let z = env();
    let b = a.book();
    let set = |e: &Env, body: Value| {
        e.call(
            "module.set_prose",
            json!({"book": b, "owner":"tpl-character", "module":"mod-prose", "template":true, "paragraphs": body}),
        );
    };
    set(
        &a,
        json!([{"heading": 1, "text": "外貌"}, {"text": "一句"}, {"heading": 1, "text": "经历"}]),
    );
    sync(&a, &z);
    // A rewrites the middle, Z adds a paragraph at the end, offline.
    set(
        &a,
        json!([{"heading": 1, "text": "外貌"}, {"text": "两句"}, {"heading": 1, "text": "经历"}]),
    );
    set(
        &z,
        json!([{"heading": 1, "text": "外貌"}, {"text": "一句"}, {"heading": 1, "text": "经历"}, {"text": "生于雨季"}]),
    );
    sync(&a, &z);
    sync(&z, &a);
    let want = json!([
        {"heading": 1, "text": "外貌"}, {"text": "两句"},
        {"heading": 1, "text": "经历"}, {"text": "生于雨季"},
    ]);
    for dev in [&a, &z] {
        assert_eq!(paragraphs(dev, &b), want);
    }
}

/// Two devices changing the fields of one template, offline and then synced:
/// each field is its own record, so both changes stand and no entry's filled
/// value is left without the field that shows it.
#[test]
fn two_devices_changing_the_fields_of_one_template_merge() {
    let a = env();
    let z = env();
    let b = a.book();
    const TPL: &str = "tpl-character";
    const MODULE: &str = "mod-fields";
    let template = |e: &Env| -> Value {
        e.out("entry_template.list", json!({"book": b}))
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == TPL)
            .unwrap()
            .clone()
    };
    let module = |e: &Env| -> Value {
        template(e)["modules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == MODULE)
            .unwrap()
            .clone()
    };
    let fields = |e: &Env| -> Vec<(String, String)> {
        let text = |v: &Value| v.as_str().unwrap().to_owned();
        module(e)["config"]["defs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| (text(&d["id"]), text(&d["name"])))
            .collect()
    };
    let change = |e: &Env, by: &dyn Fn(&mut Vec<Value>)| {
        let mut m = module(e);
        by(m["config"]["defs"].as_array_mut().unwrap());
        e.call(
            "entry_template.put_module",
            json!({"book": b, "template": TPL, "module": m}),
        );
    };
    let add = |id: &'static str, name: &'static str| {
        move |defs: &mut Vec<Value>| {
            defs.push(json!({"id": id, "name": name, "field_type": "text"}));
        }
    };
    let entry = a.out(
        "entry.create",
        json!({"book": b, "title": "阿宁", "template": TPL}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let fill = |e: &Env, field: &str, text: &str| {
        e.call(
            "module.set_field",
            json!({"book": b, "entry": entry, "module": MODULE, "field": field, "value": text}),
        );
    };
    sync(&a, &z);
    let before = fields(&a);
    assert_eq!(before, fields(&z));

    // Each adds a field and fills it.
    change(&a, &add("f-byname", "诨名"));
    fill(&a, "f-byname", "小刀");
    change(&z, &add("f-home", "籍贯"));
    fill(&z, "f-home", "江州");
    sync(&a, &z);
    sync(&z, &a);
    for dev in [&a, &z] {
        let now = fields(dev);
        for want in [("f-byname", "诨名"), ("f-home", "籍贯")] {
            assert!(
                now.iter()
                    .any(|(id, name)| (id.as_str(), name.as_str()) == want),
                "{want:?} is gone: {now:?}"
            );
        }
        assert_eq!(now.len(), before.len() + 2);
        let read = dev.out(
            "module.read",
            json!({"book": b, "entry": entry, "module": MODULE}),
        );
        assert_eq!(read["fields"]["f-byname"], "小刀");
        assert_eq!(read["fields"]["f-home"], "江州");
    }

    // One renames a field while the other takes another one away.
    change(&a, &|defs| {
        defs.iter_mut().find(|d| d["id"] == "f-byname").unwrap()["name"] = json!("绰号");
    });
    change(&z, &|defs| defs.retain(|d| d["id"] != "f-home"));
    sync(&a, &z);
    sync(&z, &a);
    for dev in [&a, &z] {
        let now = fields(dev);
        assert!(now.contains(&("f-byname".into(), "绰号".into())), "{now:?}");
        assert!(now.iter().all(|(id, _)| id != "f-home"), "{now:?}");
    }
}
