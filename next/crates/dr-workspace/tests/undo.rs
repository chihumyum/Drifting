//! Undo: object level (each command's declared inverse) and an Agent's
//! changes (by origin, from history).

mod common;

use common::*;
use dr_workspace::Actor;
use serde_json::{Value, json};

fn titles(e: &Env, b: &str) -> Vec<Value> {
    field(
        &e.out("entry.list", json!({"book": b, "parent":common::acceptance::novel_root(e.ws(),&b,"tpl-manuscript"), "trashed": true})),
        "title",
    )
}

#[test]
fn undo_and_redo_walk_the_journal() {
    let e = env();
    let b = e.book();
    let u = Actor::User;
    let c1 = e.out("entry.create", json!({"book": b, "parent": common::acceptance::novel_root(e.ws(), &b, "tpl-manuscript"), "template": "tpl-chapter", "title": "A"}))["id"].clone();
    let c2 = e.out("entry.create", json!({"book": b, "parent": common::acceptance::novel_root(e.ws(), &b, "tpl-manuscript"), "template": "tpl-chapter", "title": "B"}))["id"].clone();
    e.call("entry.update", json!({"book": b, "id": c1, "title": "A2"}));
    e.call(
        "entry.move",
        json!({"book": b, "id": c2, "parent":common::acceptance::novel_root(e.ws(),&b,"tpl-manuscript"), "index":0}),
    );
    let states = [e.out("entry.list", json!({"book": b, "parent":common::acceptance::novel_root(e.ws(),&b,"tpl-manuscript"), "trashed": true}))];
    // Undo the move, the rename, both creates (they go to the trash).
    e.ws().undo(&u).unwrap().unwrap();
    assert_eq!(
        ids(&e.out(
            "entry.list",
            json!({"book": b, "parent":common::acceptance::novel_root(e.ws(),&b,"tpl-manuscript")})
        ))[0],
        c1.as_str().unwrap()
    );
    e.ws().undo(&u).unwrap().unwrap();
    assert_eq!(titles(&e, &b)[0], "A");
    e.ws().undo(&u).unwrap().unwrap();
    e.ws().undo(&u).unwrap().unwrap();
    assert!(
        ids(&e.out(
            "entry.list",
            json!({"book": b, "parent":common::acceptance::novel_root(e.ws(),&b,"tpl-manuscript")})
        ))
        .is_empty()
    );
    // Then the book's creation; then nothing.
    e.ws().undo(&u).unwrap().unwrap();
    assert!(e.ws().undo(&u).unwrap().is_none());
    for _ in 0..5 {
        e.ws().redo(&u).unwrap().unwrap();
    }
    assert!(e.ws().redo(&u).unwrap().is_none());
    assert_eq!(
        e.out("entry.list", json!({"book": b, "parent":common::acceptance::novel_root(e.ws(),&b,"tpl-manuscript"), "trashed": true})),
        states[0]
    );
}

#[test]
fn a_new_command_clears_redo_and_actors_have_their_own_stacks() {
    let e = env();
    let b = e.book();
    let u = Actor::User;
    let agent = Actor::agent("s", 1, "c");
    e.out("entry.create", json!({"book": b, "parent": common::acceptance::novel_root(e.ws(), &b, "tpl-manuscript"), "template": "tpl-chapter", "title": "Mine"}));
    call(
        e.ws(),
        &agent,
        "entry.create",
        json!({"book": b, "parent": common::acceptance::novel_root(e.ws(), &b, "tpl-manuscript"), "template": "tpl-chapter", "title": "Agent's"}),
    );
    // The author's undo skips the Agent's command.
    e.ws().undo(&u).unwrap().unwrap();
    assert_eq!(
        field(&e.out("entry.list", json!({"book": b, "parent":common::acceptance::novel_root(e.ws(),&b,"tpl-manuscript")})), "title"),
        [json!("Agent's")]
    );
    common::acceptance::novel_entry(e.ws(), &b, "tpl-idea", "x", None);
    assert!(
        e.ws().redo(&u).unwrap().is_none(),
        "redo cleared by a new command"
    );
    // The Agent's own stack.
    e.ws().undo(&agent).unwrap().unwrap();
    assert!(
        ids(&e.out(
            "entry.list",
            json!({"book": b, "parent":common::acceptance::novel_root(e.ws(),&b,"tpl-manuscript")})
        ))
        .is_empty()
    );
}

#[test]
fn the_editor_layer_undoes_only_the_authors_typing() {
    let e = env();
    let b = e.book();
    let c = e.out(
        "entry.create", json!({"book": b, "parent": common::acceptance::novel_root(e.ws(), &b, "tpl-manuscript"), "template": "tpl-chapter", "title": "One", "bodies": {"mod-prose": "开头。"}}),
    )["id"]
        .clone();
    let doc = format!("body:{}/mod-prose", c.as_str().unwrap());
    let s = e.ws().prose_session(&doc).unwrap();
    s.edit(|t| t.insert_text(0, "作者")).unwrap();
    // An Agent writes in between: the author's undo leaves it alone.
    call(
        e.ws(),
        &Actor::agent("s", 1, "c"),
        "prose.replace",
        json!({"doc": doc, "find": "开头", "replace": "起首"}),
    );
    let text = |e: &Env| e.out("prose.read", json!({"doc": doc}))["paragraphs"][0]["text"].clone();
    assert_eq!(text(&e), "作者起首。");
    assert!(s.can_undo());
    assert!(s.undo().unwrap());
    assert_eq!(
        text(&e),
        "起首。",
        "the author's insertion undone, the Agent's edit kept"
    );
    assert!(s.redo().unwrap());
    assert_eq!(text(&e), "作者起首。");
    // Durable like any editor step.
    drop(s);
    let mut e = e;
    e.reopen();
    assert_eq!(
        e.out("prose.read", json!({"doc": doc}))["paragraphs"][0]["text"],
        "作者起首。"
    );
}

/// The author's commands on an open document (the command palette, the
/// Agent panel acting for the author, an object-level undo) are not steps of
/// the editor: its Undo takes back only its own typing, the journal undoes
/// the command, and either order leaves the other's change alone.
#[test]
fn the_editors_undo_leaves_the_authors_commands_to_the_journal() {
    let e = env();
    let b = e.book();
    let c = e.out(
        "entry.create", json!({"book": b, "parent": common::acceptance::novel_root(e.ws(), &b, "tpl-manuscript"), "template": "tpl-chapter", "title": "One", "bodies": {"mod-prose": "开头。"}}),
    )["id"]
        .clone();
    let doc = format!("body:{}/mod-prose", c.as_str().unwrap());
    let s = e.ws().prose_session(&doc).unwrap();
    let text = |e: &Env| e.out("prose.read", json!({"doc": doc}))["paragraphs"][0]["text"].clone();
    s.edit(|t| t.insert_text(0, "作者")).unwrap();
    // The author, from the command palette, on the open chapter.
    e.call(
        "prose.replace",
        json!({"doc": doc, "find": "开头", "replace": "起首"}),
    );
    assert_eq!(text(&e), "作者起首。");
    // Stored as the author's command (dr-store's `Origin::Command`), which
    // counts as the author's write everywhere.
    let rows = e.ws().library().updates_since(&doc, 0).unwrap();
    assert_eq!(rows.last().unwrap().origin, "user:command");
    assert!(dr_store::Origin::parse(&rows.last().unwrap().origin).is_some_and(|o| o.is_author()));
    // The editor's one step is the typing; the command is not on its stack.
    assert!(s.undo().unwrap());
    assert_eq!(text(&e), "起首。");
    assert!(!s.can_undo(), "the command is not an editor step");
    assert!(!s.undo().unwrap());
    assert_eq!(text(&e), "起首。");
    // The journal undoes the command, and that is no editor step either.
    assert!(e.ws().undo(&Actor::User).unwrap().is_some());
    assert_eq!(text(&e), "开头。");
    assert!(!s.can_undo());
    // The editor's redo still brings its typing back, after both.
    assert!(s.redo().unwrap());
    assert_eq!(text(&e), "作者开头。");
    // The other order: typing, a command, the journal's undo first.
    e.call(
        "prose.replace",
        json!({"doc": doc, "find": "开头", "replace": "起首"}),
    );
    s.edit(|t| t.insert_text(0, "又")).unwrap();
    assert!(e.ws().undo(&Actor::User).unwrap().is_some());
    assert_eq!(text(&e), "又作者开头。");
    assert!(s.undo().unwrap());
    assert_eq!(text(&e), "作者开头。", "the editor undid its own step");
}

#[test]
fn the_journal_survives_a_restart() {
    let mut e = env();
    let b = e.book();
    let c = e.out("entry.create", json!({"book": b, "parent": common::acceptance::novel_root(e.ws(), &b, "tpl-manuscript"), "template": "tpl-chapter", "title": "A"}))["id"].clone();
    e.call("entry.update", json!({"book": b, "id": c, "title": "B"}));
    e.reopen();
    // The rows are in library.sqlite: the same stacks after reopening.
    let rows = e.ws().journal(Some("user"), 10).unwrap();
    assert_eq!(
        rows.iter().map(|r| r.command.as_str()).collect::<Vec<_>>(),
        ["entry.update", "entry.create", "project.create"]
    );
    e.ws().undo(&Actor::User).unwrap().unwrap();
    assert_eq!(titles(&e, &b)[0], "A");
    e.reopen();
    e.ws().redo(&Actor::User).unwrap().unwrap();
    assert_eq!(titles(&e, &b)[0], "B");
    let states: Vec<String> = e
        .ws()
        .journal(Some("user"), 10)
        .unwrap()
        .into_iter()
        .map(|r| r.state)
        .collect();
    assert_eq!(states, ["live", "live", "live"]);
}

#[test]
fn an_actor_keeps_its_newest_rows() {
    let e = env();
    let b = e.book();
    let c = e.out("entry.create", json!({"book": b, "parent": common::acceptance::novel_root(e.ws(), &b, "tpl-manuscript"), "template": "tpl-chapter", "title": "T"}))["id"].clone();
    let keep = dr_workspace::journal::KEEP as usize;
    for i in 0..keep + 70 {
        e.call(
            "entry.update",
            json!({"book": b, "id": c, "title": format!("s{i}")}),
        );
    }
    let rows = e.ws().journal(Some("user"), 2 * keep).unwrap();
    assert!(
        (keep..=keep + 64).contains(&rows.len()),
        "{} rows kept (limit {keep})",
        rows.len()
    );
    assert_eq!(rows[0].command, "entry.update");
    // Other actors are not touched.
    let agent = Actor::agent("s", 1, "c");
    call(
        e.ws(),
        &agent,
        "entry.update",
        json!({"book": b, "id": c, "title": "U"}),
    );
    assert_eq!(e.ws().journal(Some("agent:s"), 10).unwrap().len(), 1);
}

/// The window's undo (⌘Z outside the prose, the notice's 「撤销」): within
/// one book, only the row it was offered for when it names one, never the
/// book's creation, never an Agent's command.
#[test]
fn undo_in_a_book_takes_back_that_books_latest_command_of_the_author_only() {
    let e = env();
    let a = e.book();
    let b = e.book();
    let u = Actor::User;
    let agent = Actor::agent("s", 1, "c");
    let root = |book: &str| common::acceptance::novel_root(e.ws(), &book, "tpl-manuscript");
    let made = e.call(
        "entry.create",
        json!({"book": a, "parent": root(&a), "template": "tpl-chapter", "title": "A"}),
    );
    let seq = made["journal"].as_i64().expect("a journal row");
    let id = made["output"]["id"].as_str().unwrap().to_owned();
    // Later: the author in the other book, an Agent in this one.
    e.out(
        "entry.create",
        json!({"book": b, "parent": root(&b), "template": "tpl-chapter", "title": "B"}),
    );
    call(
        e.ws(),
        &agent,
        "entry.update",
        json!({"book": a, "id": id, "title": "Agent's"}),
    );
    let live = |book: &str| {
        field(
            &e.out("entry.list", json!({"book": book, "parent": root(book)})),
            "title",
        )
    };
    // An offer for another row undoes nothing.
    assert!(e.ws().undo_in(&u, &a, Some(seq + 1000)).unwrap().is_none());
    assert_eq!(live(&a), [json!("Agent's")]);
    // The author's latest in this book: the create, not the other book's,
    // not the Agent's (which is on its own stack).
    let undone = e.ws().undo_in(&u, &a, Some(seq)).unwrap().unwrap();
    assert_eq!(undone.entry.seq, seq);
    assert_eq!(undone.entry.command, "entry.create");
    assert_eq!(undone.entry.book.as_deref(), Some(a.as_str()));
    assert_eq!(undone.entry.state, "undone");
    assert!(
        undone
            .entry
            .effects
            .iter()
            .any(|f| f.kind == "entry" && f.id == id && f.name.as_deref() == Some("A"))
    );
    assert!(live(&a).is_empty());
    assert_eq!(live(&b), [json!("B")]);
    assert_eq!(
        e.ws().journal(Some("agent:s"), 10).unwrap()[0].state,
        "live",
        "the Agent's command is not undone by the author"
    );
    // Then nothing: the book's own creation is never undone from inside it.
    assert!(e.ws().undo_in(&u, &a, None).unwrap().is_none());
    assert!(
        e.out("book.list", json!({}))
            .as_array()
            .unwrap()
            .iter()
            .any(|book| book["id"] == a.as_str()),
        "the book is still on the shelf"
    );
    // Redo, the same row only.
    assert!(e.ws().redo_in(&u, &a, Some(seq + 1)).unwrap().is_none());
    assert!(e.ws().redo_in(&u, &b, None).unwrap().is_none());
    let redone = e.ws().redo_in(&u, &a, Some(seq)).unwrap().unwrap();
    assert_eq!(redone.entry.seq, seq);
    assert_eq!(redone.entry.state, "live");
    assert_eq!(live(&a), [json!("Agent's")]);
    assert!(e.ws().redo_in(&u, &a, None).unwrap().is_none());
}

/// An undo is a step of the one who made it: what an Agent or another device
/// wrote in the same entry since stays, and so does a place it wrote over.
#[test]
fn an_undo_leaves_what_others_wrote_since() {
    let e = env();
    let b = e.book();
    let u = Actor::User;
    let agent = Actor::agent("later", 1, "write");
    let who = acceptance::novel_entry(e.ws(), &b, "tpl-character", "沈砚", None)["id"].clone();
    let people = e.out("entry.get", json!({"book": b, "id": who}))["parent"].clone();
    let field = |field: &str, value: Value| json!({"book": b, "entry": who, "module": "mod-fields", "field": field, "value": value});
    let read = || {
        let entry = e.out("entry.get", json!({"book": b, "id": who}));
        let fields = e.out(
            "module.read",
            json!({"book": b, "entry": who, "module": "mod-fields"}),
        );
        (entry["title"].clone(), fields["fields"].clone())
    };

    e.call(
        "entry.update",
        json!({"book": b, "id": who, "title": "沈砚之"}),
    );
    call(
        e.ws(),
        &agent,
        "module.set_field",
        field("summary", json!("后来写的")),
    );
    let (_, written) = read();
    let undone = e.ws().undo(&u).unwrap().unwrap();
    assert!(!undone.kept, "nobody wrote in the title");
    assert_eq!(read(), (json!("沈砚"), written.clone()));
    let redone = e.ws().redo(&u).unwrap().unwrap();
    assert!(!redone.kept);
    assert_eq!(read(), (json!("沈砚之"), written.clone()));

    // Moved, and moved back: the same.
    let elsewhere = e.out(
        "entry.create",
        json!({"book": b, "parent": people, "title": "旧人", "level": true}),
    )["id"]
        .clone();
    e.call(
        "entry.move",
        json!({"book": b, "id": who, "parent": elsewhere}),
    );
    call(
        e.ws(),
        &agent,
        "module.set_field",
        field("summary", json!("又写了一遍")),
    );
    let (_, written) = read();
    e.ws().undo(&u).unwrap().unwrap();
    assert_eq!(read(), (json!("沈砚之"), written));
    let entry = e.out("entry.get", json!({"book": b, "id": who}));
    assert_eq!(entry["parent"], people);

    // The Agent wrote over the author's words: they stay the Agent's, the
    // outcome says so, and the next undo goes on to the step before.
    e.call(
        "entry.update",
        json!({"book": b, "id": who, "title": "沈砚秋"}),
    );
    e.call("module.set_field", field("summary", json!("作者写的")));
    call(
        e.ws(),
        &agent,
        "module.set_field",
        field("summary", json!("盖过去的")),
    );
    let (_, written) = read();
    let undone = e.ws().undo(&u).unwrap().unwrap();
    assert!(undone.kept && undone.effects.is_empty(), "{undone:?}");
    assert_eq!(read(), (json!("沈砚秋"), written.clone()));
    let undone = e.ws().undo(&u).unwrap().unwrap();
    assert!(!undone.kept);
    assert_eq!(read(), (json!("沈砚之"), written));
}

/// A step of two parts: the one the Agent wrote over stays, the other goes
/// back.
#[test]
fn an_undo_takes_back_the_part_nobody_wrote_over() {
    let e = env();
    let b = e.book();
    let u = Actor::User;
    let agent = Actor::agent("later", 1, "write");
    let id = e.out("comment.create", json!({"book": b, "body": "初稿"}))["id"].clone();
    let read = || {
        let comment = e.out("comment.list", json!({"book": b}))[0].clone();
        (comment["body"]["text"].clone(), comment["status"].clone())
    };
    let (_, open) = read();
    e.call(
        "comment.update",
        json!({"book": b, "id": id, "body": "二稿", "status": "resolved"}),
    );
    let (_, resolved) = read();
    assert_ne!(open, resolved);
    call(
        e.ws(),
        &agent,
        "comment.update",
        json!({"book": b, "id": id, "body": "Agent 的"}),
    );
    let undone = e.ws().undo(&u).unwrap().unwrap();
    assert!(undone.kept && !undone.effects.is_empty(), "{undone:?}");
    assert_eq!(read(), (json!("Agent 的"), open));
    e.ws().redo(&u).unwrap().unwrap();
    assert_eq!(read(), (json!("Agent 的"), resolved));
}

/// Two cells of one table are two places.
#[test]
fn an_undo_in_a_table_leaves_the_cells_others_wrote() {
    let e = env();
    let b = e.book();
    let u = Actor::User;
    let agent = Actor::agent("later", 1, "write");
    let chapter = acceptance::novel_entry(e.ws(), &b, "tpl-chapter", "一", None)["id"].clone();
    let at = json!({"book": b, "entry": chapter, "module": "mod-plot-grid"});
    let read = || e.out("module.read", at.clone())["grid"].clone();
    let texts = || -> Vec<String> {
        let mut texts: Vec<String> = read()["cells"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|c| c["text"].as_str().map(str::to_owned))
            .filter(|t| !t.is_empty())
            .collect();
        texts.sort();
        texts
    };
    let put = |actor: &Actor, change: &dyn Fn(&mut Value)| {
        let mut grid = read();
        change(&mut grid);
        let mut input = at.clone();
        input["grid"] = grid;
        call(e.ws(), actor, "module.put_grid", input);
    };
    put(&u, &|grid| {
        grid["rows"] = json!([{"id": "r1", "label": "", "pos": "a1"}]);
        grid["columns"] = json!([
            {"id": "c1", "label": "", "pos": "a1"},
            {"id": "c2", "label": "", "pos": "a2"},
        ]);
    });
    let cell =
        |row: &str, column: &str, text: &str| json!({"row": row, "column": column, "text": text});
    put(&u, &|grid| {
        grid["cells"]
            .as_array_mut()
            .unwrap()
            .push(cell("r1", "c1", "作者的"));
    });
    put(&agent, &|grid| {
        grid["cells"]
            .as_array_mut()
            .unwrap()
            .push(cell("r1", "c2", "帮手的"));
    });
    assert_eq!(texts(), ["作者的", "帮手的"]);
    e.ws().undo(&u).unwrap().unwrap();
    assert_eq!(texts(), ["帮手的"]);
    e.ws().redo(&u).unwrap().unwrap();
    assert_eq!(texts(), ["作者的", "帮手的"]);
}

/// The first thing written in a table, taken back, does not come up again
/// with the next one: the table is empty, not hidden.
#[test]
fn what_was_undone_stays_gone_when_the_next_one_is_written() {
    let e = env();
    let b = e.book();
    let u = Actor::User;
    let who = acceptance::novel_entry(e.ws(), &b, "tpl-character", "丁人", None)["id"].clone();
    let read = |module: &str, of: &str| {
        e.out(
            "module.read",
            json!({"book": b, "entry": who, "module": module}),
        )[of]
            .clone()
    };
    let set = |field: &str, value: Value| {
        e.call(
            "module.set_field",
            json!({"book": b, "entry": who, "module": "mod-fields", "field": field, "value": value}),
        );
    };
    set("summary", json!("写错了的摘要"));
    e.ws().undo(&u).unwrap().unwrap();
    set("aliases", json!(["阿丁"]));
    let fields = read("mod-fields", "fields");
    assert_eq!(
        fields.as_object().unwrap().keys().collect::<Vec<_>>(),
        ["aliases"]
    );

    let row = |id: &str, key: &str| {
        e.call(
            "module.put_kv",
            json!({"book": b, "entry": who, "module": "mod-kv", "row": {"id": id, "key": key, "value": "值"}}),
        );
    };
    row("wrong", "写错了的一行");
    e.ws().undo(&u).unwrap().unwrap();
    row("right", "口头禅");
    let rows = read("mod-kv", "kv");
    assert_eq!(field(&rows, "key"), [json!("口头禅")]);
}
