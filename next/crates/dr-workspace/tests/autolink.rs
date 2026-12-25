//! Automatic entity links in text other writers put in
//! (`dr_workspace::autolink`): an Agent's names wholly inside its new text
//! are linked in the same commit; the author's text around it is never
//! touched; undo takes the links back with the text; the author's own
//! commands link nothing (the editor links what the author types).

mod common;

use common::*;
use dr_workspace::Actor;
use serde_json::{Value, json};

fn agent() -> Actor {
    Actor::agent("s", 1, "c")
}

/// `name` as the Agent of session "s", turn 1.
fn by_agent(e: &Env, name: &str, input: Value) -> Value {
    call(e.ws(), &agent(), name, input)["output"].clone()
}

/// The entity links of `doc` as (linked text, target id).
fn links(e: &Env, doc: &str) -> Vec<(String, String)> {
    let s = e.ws().prose_session(doc).unwrap();
    let r = s.reader();
    let v = r.view();
    let text: Vec<char> = v.plain_text().chars().collect();
    let mut out: Vec<(String, String)> = v
        .entity_links()
        .into_iter()
        .map(|(range, l)| (text[range].iter().collect(), l.target))
        .collect();
    out.sort();
    out
}

fn element(e: &Env, b: &str, name: &str) -> String {
    common::acceptance::novel_entry(e.ws(), b, "tpl-character", name, None)["id"]
        .as_str()
        .unwrap()
        .into()
}

/// A chapter the Agent writes, with `text`.
fn chapter(e: &Env, b: &str, title: &str, text: &str) -> String {
    let id = by_agent(
        e,
        "entry.create", json!({"book": b, "parent": common::acceptance::novel_root(e.ws(), &b, "tpl-manuscript"), "template": "tpl-chapter", "title": title, "bodies": {"mod-prose": text}}),
    )["id"]
        .as_str()
        .unwrap()
        .to_string();
    format!("body:{id}/mod-prose")
}

#[test]
fn an_agents_text_gets_its_names_linked_and_the_authors_does_not() {
    let e = env();
    let b = e.book();
    let anna = element(&e, &b, "安娜");
    // The new name looks through the text that is there before it, in the
    // background (`autolink::backfill`): not through what comes below.
    assert!(
        e.ws()
            .wait_for_link_backfill(std::time::Duration::from_secs(30))
    );
    // The author's chapter: the author's words, not linked by a command.
    let id = e.out(
        "entry.create", json!({"book": b, "parent": common::acceptance::novel_root(e.ws(), &b, "tpl-manuscript"), "template": "tpl-chapter", "title": "雨夜", "bodies": {"mod-prose": "安娜站在门口。"}}),
    )["id"]
        .as_str()
        .unwrap()
        .to_string();
    let doc = format!("body:{id}/mod-prose");
    assert!(links(&e, &doc).is_empty());
    let out = e.out(
        "prose.replace",
        json!({"doc": doc, "find": "门口", "replace": "门口等安娜"}),
    );
    assert_eq!(out["linked"], 0, "the author's command links nothing");
    let point = e.out("entry_snapshot.create", json!({"book":b,"entry":id}))["id"].clone();
    // The Agent writes next to the author's text: only its own 安娜.
    let out = by_agent(
        &e,
        "prose.replace",
        json!({"doc": doc, "find": "等安娜", "replace": "，安娜的伞还在滴水"}),
    );
    assert_eq!(out["linked"], 1);
    let got = links(&e, &doc);
    assert_eq!(got, [("安娜".to_string(), anna)]);
    let text = e.out("prose.read", json!({"doc": doc}))["paragraphs"][0]["text"].clone();
    assert_eq!(text, "安娜站在门口，安娜的伞还在滴水。");
    // Not the author's 安娜 at the start: the link is the Agent's one.
    let s = e.ws().prose_session(&doc).unwrap();
    let ranges: Vec<_> = s
        .reader()
        .view()
        .entity_links()
        .into_iter()
        .map(|(r, _)| r)
        .collect();
    assert_eq!(ranges, vec![std::ops::Range { start: 7, end: 9 }]);
    drop(s);
    // The Agent's undo takes the text and its link back.
    let expected = e.out(
        "entry_snapshot.preview",
        json!({"book":b,"entry":id,"point":point}),
    )["expected"]
        .clone();
    e.call(
        "entry_snapshot.restore",
        json!({"book":b,"entry":id,"point":point,"expected":expected}),
    );
    assert!(links(&e, &doc).is_empty());
}

#[test]
fn undoing_the_command_takes_its_links_with_it() {
    let e = env();
    let b = e.book();
    element(&e, &b, "沈知微");
    let doc = chapter(&e, &b, "一", "她来了。");
    by_agent(
        &e,
        "prose.replace",
        json!({"doc": doc, "find": "她", "replace": "沈知微"}),
    );
    assert_eq!(links(&e, &doc).len(), 1);
    // The Agent's own journal step.
    e.ws().undo(&agent()).unwrap().unwrap();
    assert!(links(&e, &doc).is_empty());
    assert_eq!(
        e.out("prose.read", json!({"doc": doc}))["paragraphs"][0]["text"],
        "她来了。"
    );
}

#[test]
fn a_name_across_the_edge_of_the_new_text_stays_unlinked() {
    let e = env();
    let b = e.book();
    element(&e, &b, "安娜");
    let doc = chapter(&e, &b, "一", "安来了。");
    // The replaced passage 「安娜来」 holds the whole name.
    let out = by_agent(
        &e,
        "prose.replace",
        json!({"doc": doc, "find": "安来", "replace": "安娜来"}),
    );
    assert_eq!(out["linked"], 1);
    // 「安」 was there before, 「娜」 is new: split across the edge.
    let doc2 = chapter(&e, &b, "二", "安来了。");
    let out = by_agent(
        &e,
        "prose.replace",
        json!({"doc": doc2, "find": "来", "replace": "娜来"}),
    );
    assert_eq!(out["linked"], 0);
    assert!(links(&e, &doc2).is_empty());
}

#[test]
fn the_authors_setting_turns_it_off() {
    let e = env();
    let b = e.book();
    element(&e, &b, "安娜");
    e.ws().set_auto_links(false);
    let doc = chapter(&e, &b, "一", "安娜。");
    assert!(links(&e, &doc).is_empty());
    let out = by_agent(
        &e,
        "prose.replace",
        json!({"doc": doc, "find": "。", "replace": "，安娜。"}),
    );
    assert_eq!(out["linked"], 0);
    e.ws().set_auto_links(true);
    let out = by_agent(
        &e,
        "prose.replace",
        json!({"doc": doc, "find": "，安娜。", "replace": "，又是安娜。"}),
    );
    assert_eq!(out["linked"], 1);
}

#[test]
fn trashed_elements_are_not_linked() {
    let e = env();
    let b = e.book();
    let anna = element(&e, &b, "安娜");
    e.call("entry.trash", json!({"book": b, "id": anna}));
    let doc = chapter(&e, &b, "一", "安娜。");
    assert!(links(&e, &doc).is_empty());
}

#[test]
fn every_page_an_agent_creates_with_text_links_names() {
    let e = env();
    let b = e.book();
    let anna = element(&e, &b, "安娜");
    let note = by_agent(
        &e,
        "entry.create",
        json!({
            "book": b,
            "template": "tpl-note",
            "title": "笔记",
            "bodies": {"mod-prose": "安娜的笔记。"}
        }),
    );
    let doc = format!("body:{}/mod-prose", note["id"].as_str().unwrap());
    assert_eq!(links(&e, &doc), [("安娜".to_string(), anna.clone())]);
    let line = common::acceptance::novel_entry_as(
        &agent(),
        e.ws(),
        &b,
        "tpl-idea",
        "主线",
        Some("安娜的线。"),
    );
    let doc = format!("body:{}/mod-prose", line["id"].as_str().unwrap());
    assert_eq!(links(&e, &doc), [("安娜".to_string(), anna)]);
}

#[test]
fn the_plan_leaves_a_name_someone_else_links_exactly() {
    use dr_model::kind::EntityKind;
    use dr_text::autolink::{LinkMatcher, LinkName, LinkTarget};
    use dr_workspace::autolink::{LinkEdit, LinkRun, plan};
    let t = |id: &str| LinkTarget::new(EntityKind::Entry, id);
    let names = LinkMatcher::new([
        LinkName::new("安娜", t("new")),
        LinkName::new("沈知微", t("long")),
        LinkName::new("知微", t("short")),
    ]);
    let run = |r: std::ops::Range<usize>, id: &str| LinkRun {
        range: r,
        target: id.into(),
    };
    // 「安娜」 linked to the one who had the name before: theirs.
    assert!(plan("安娜来了", &[run(0..2, "old")], &names, 0..4).is_empty());
    // A link reaching outside the name: left alone too.
    assert!(plan("安娜来了", &[run(0..3, "old")], &names, 0..4).is_empty());
    // A shorter link inside a longer name gives way.
    assert_eq!(
        plan("沈知微", &[run(1..3, "short")], &names, 0..3),
        [
            LinkEdit::Unlink {
                range: 1..3,
                target: "short".into()
            },
            LinkEdit::Link {
                range: 0..3,
                target: t("long")
            },
        ]
    );
    // Half linked to its target: linked whole; outside `within`: nothing.
    assert_eq!(
        plan("安娜", &[run(0..1, "new")], &names, 0..2),
        [LinkEdit::Link {
            range: 0..2,
            target: t("new")
        }]
    );
    assert!(plan("安娜", &[], &names, 0..1).is_empty());
}

/// A Latin name is linked only between word boundaries (the author,
/// 2026-12-04, r1204b A): 「Eliza」 is not linked inside 「Elizabeth」 in an
/// Agent's text; 「阿Q」 before 「正传」 still is.
#[test]
fn an_agents_latin_names_are_linked_only_between_word_boundaries() {
    let e = env();
    let b = e.book();
    let liz = element(&e, &b, "Elizabeth Bennet");
    e.call(
        "module.set_field",
        json!({"book": b, "entry": liz, "module": "mod-fields", "field": "aliases", "value": ["Eliza"]}),
    );
    let q = element(&e, &b, "阿Q");
    let doc = chapter(
        &e,
        &b,
        "一",
        "Elizabeth smiled; Eliza's sister did not. Elizabeth Bennet left. 阿Q正传。",
    );
    assert_eq!(
        links(&e, &doc),
        [
            ("Eliza".to_string(), liz.clone()),
            ("Elizabeth Bennet".to_string(), liz.clone()),
            ("阿Q".to_string(), q),
        ]
    );
    // An Agent writing 「Eliza」 right before the author's 「beth」.
    let doc2 = e.out(
        "entry.create", json!({"book": b, "parent": common::acceptance::novel_root(e.ws(), &b, "tpl-manuscript"), "template": "tpl-chapter", "title": "二", "bodies": {"mod-prose": "Xbeth came."}}),
    )["id"]
        .as_str()
        .map(|id| format!("body:{id}/mod-prose"))
        .unwrap();
    let out = by_agent(
        &e,
        "prose.replace",
        json!({"doc": doc2, "find": "X", "replace": "Eliza"}),
    );
    assert_eq!(out["linked"], 0);
    assert!(links(&e, &doc2).is_empty());
}
