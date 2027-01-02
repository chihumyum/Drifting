//! RL (`kernel-v5.md` §19 「右栏的『关系』」, `v5-tracks.md` § RL): the right
//! sidebar's 「关系」 on GPUI's test platform over a real workspace with
//! dr-testkit's tiny seed: renaming (a taken name refused, the draft kept),
//! the direction and back, a description with an @ link, a draft row
//! written once both sides have an entry, adding to and taking from a
//! side, deleting rows down to the card going, 「当前」 on an entry's page,
//! the row the pointer is on for the prose, writes from elsewhere showing,
//! one undo step a write, and `RevealRelationRow` in the shell.

use std::rc::Rc;
use std::time::{Duration, Instant};

use dr_model::v3::{RelationDirection, RelationSide};
use dr_shell::book::Book;
use dr_shell::nav::Target;
use dr_shell::{Services, SettingsFile, ShellInfo, Workspace as Shell};
use dr_view_relations::rail::{RelationsRail, RowKey, open_rails};
use dr_workspace::{Actor, Workspace};
use gpui::{
    AppContext as _, Entity, ParentElement as _, Styled as _, TestAppContext, VisualTestContext,
    WeakEntity, div, px, size,
};
use serde_json::{Value, json};

fn call(ws: &Workspace, name: &str, input: Value) -> Value {
    ws.call(&Actor::User, name, input)
        .unwrap_or_else(|e| panic!("{name}: {e}"))["output"]
        .clone()
}

struct Env {
    _dir: tempfile::TempDir,
    ws: Workspace,
    book: String,
    /// Live entries with a title, the tiny seed's own.
    entries: Vec<(String, String)>,
}

fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let store =
        dr_store::Library::open(dir.path(), dr_workspace::library_options("0.2.0-dev")).unwrap();
    let made = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    let book = made.books[0].book_id().to_string();
    made.write_to(&store).unwrap();
    store.close().unwrap();
    let ws = Workspace::open_dir(dir.path(), "0.2.0-dev").unwrap();
    let b = Book::load(&ws, &book).unwrap();
    let entries = b
        .v3()
        .unwrap()
        .entries
        .iter()
        .filter(|e| !e.title.trim().is_empty() && e.parent.is_some())
        .map(|e| (e.id.clone(), e.title.clone()))
        .collect();
    Env {
        _dir: dir,
        ws,
        book,
        entries,
    }
}

fn info() -> ShellInfo {
    ShellInfo {
        app_name: "Drifting Next",
        bundle_id: "cc.drifting.next.dev",
        version: "0.2.0-dev",
        url_scheme: "drifting-next-dev",
        forced_appearance: None,
    }
}

fn init(cx: &mut TestAppContext, services: Services) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_shell::init(info(), services, SettingsFile::in_memory(), cx);
        dr_shell::strings::Strings::install(dr_i18n::Locale::ZhCn, cx);
    });
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

fn wait_for(
    cx: &mut VisualTestContext,
    what: &str,
    mut done: impl FnMut(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.executor().advance_clock(Duration::from_millis(40));
        draw(cx);
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// The rail alone in a 360 × 900 window on `e`'s book; names it opens are
/// recorded.
fn open(
    cx: &mut TestAppContext,
    e: &Env,
) -> (
    Entity<RelationsRail>,
    VisualTestContext,
    Rc<std::cell::RefCell<Vec<String>>>,
) {
    init(cx, Services::default());
    let book = Rc::new(Book::load(&e.ws, &e.book).unwrap());
    let lib = e.ws.clone();
    let window = cx.add_window(move |window, cx| {
        RelationsRail::new(WeakEntity::new_invalid(), Some(lib), book, window, cx)
    });
    let rail = window.root(cx).unwrap();
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.update(|window, _| window.activate_window());
    vcx.simulate_resize(size(px(360.), px(900.)));
    let opened = Rc::new(std::cell::RefCell::new(Vec::new()));
    let record = opened.clone();
    rail.update(&mut vcx, |r, _| {
        r.set_open(Rc::new(move |id, _, _| {
            record.borrow_mut().push(id.to_owned())
        }))
    });
    settle(&rail, &mut vcx);
    (rail, vcx, opened)
}

/// Waits until the rail has read the book and no write is out.
fn settle(rail: &Entity<RelationsRail>, cx: &mut VisualTestContext) {
    wait_for(cx, "the rail to settle", |cx| {
        rail.read_with(cx, |r, _| r.is_loaded())
    });
}

/// The relation named `name` as the book lists it.
fn relation(e: &Env, name: &str) -> Option<Value> {
    call(&e.ws, "relation_type.list", json!({"book": e.book}))
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == name)
        .cloned()
}

fn pair(e: &Env, left: &str, right: &str, name: &str, direction: &str) -> Value {
    let known = relation(e, name);
    let input = match &known {
        Some(r) => json!({"book": e.book, "left": left, "right": right, "relation_type": r["id"]}),
        None => json!({"book": e.book, "left": left, "right": right,
            "new_type": {"name": name, "direction": direction}}),
    };
    call(&e.ws, "relation_row.create_pair", input)
}

fn rail_relation<'a>(
    rail: &'a RelationsRail,
    name: &str,
) -> Option<&'a dr_workspace::commands::v3::relations::RelationInfo> {
    rail.relations().iter().find(|r| r.name == name)
}

#[gpui::test]
fn a_name_is_changed_in_place_and_a_taken_one_is_refused(cx: &mut TestAppContext) {
    let e = env();
    let [a, b, c] = [&e.entries[0].0, &e.entries[1].0, &e.entries[2].0];
    pair(&e, a, b, "RL 冤家", "symmetric");
    pair(&e, a, c, "RL 欺辱", "directed");
    let (rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;
    let id = rail.read_with(cx, |r, _| rail_relation(r, "RL 冤家").unwrap().id.clone());

    // A taken name: refused, the draft kept, 未能保存.
    cx.update(|window, cx| rail.update(cx, |r, cx| r.start_rename(Some(id.clone()), window, cx)));
    draw(cx);
    cx.simulate_input("RL 欺辱");
    cx.simulate_keystrokes("enter");
    wait_for(cx, "the refusal", |cx| {
        rail.read_with(cx, |r, _| r.rename.as_ref().is_some_and(|n| n.failed))
    });
    assert_eq!(relation(&e, "RL 冤家").unwrap()["id"], json!(id));
    let kept = rail.read_with(cx, |r, cx| r.rename.as_ref().unwrap().field.read(cx).text());
    assert_eq!(kept, "RL 欺辱", "the draft stays");

    // Another name, and 重试.
    let field = rail.read_with(cx, |r, _| r.rename.as_ref().unwrap().field.clone());
    field.update(cx, |f, cx| f.set_text("RL 仇人", cx));
    cx.update(|window, cx| rail.update(cx, |r, cx| r.retry(window, cx)));
    settle(&rail, cx);
    assert!(rail.read_with(cx, |r, _| r.rename.is_none()));
    assert_eq!(relation(&e, "RL 仇人").unwrap()["id"], json!(id));
    assert!(rail.read_with(cx, |r, _| rail_relation(r, "RL 仇人").is_some()));

    // One undo step puts the old name back.
    e.ws.undo_in(&Actor::User, &e.book, None).unwrap().unwrap();
    assert!(relation(&e, "RL 冤家").is_some());
    settle(&rail, cx);
    wait_for(cx, "the rail to follow the undo", |cx| {
        rail.read_with(cx, |r, _| rail_relation(r, "RL 冤家").is_some())
    });
}

#[gpui::test]
fn the_direction_switches_for_the_whole_card_and_keeps_the_sides(cx: &mut TestAppContext) {
    let e = env();
    let [a, b, c] = [&e.entries[0].0, &e.entries[1].0, &e.entries[2].0];
    pair(&e, a, b, "RL 欺辱", "directed");
    pair(&e, c, b, "RL 欺辱", "directed");
    let before = relation(&e, "RL 欺辱").unwrap()["rows"].clone();
    let (rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;
    let id = rail.read_with(cx, |r, _| rail_relation(r, "RL 欺辱").unwrap().id.clone());
    rail.update(cx, |r, cx| r.toggle_direction(&id, cx));
    settle(&rail, cx);
    assert_eq!(relation(&e, "RL 欺辱").unwrap()["direction"], "symmetric");
    rail.update(cx, |r, cx| r.toggle_direction(&id, cx));
    settle(&rail, cx);
    let after = relation(&e, "RL 欺辱").unwrap();
    assert_eq!(after["direction"], "directed");
    assert_eq!(after["rows"], before, "left and right stay where they were");
    assert_eq!(
        rail.read_with(cx, |r, _| rail_relation(r, "RL 欺辱").unwrap().direction),
        RelationDirection::Directed
    );
}

#[gpui::test]
fn a_description_takes_an_entry_picked_with_at(cx: &mut TestAppContext) {
    let e = env();
    let [a, b] = [&e.entries[0].0, &e.entries[1].0];
    pair(&e, a, b, "RL 本家", "symmetric");
    let entry =
        dr_testkit::seed::acceptance::novel_entry(&e.ws, &e.book, "tpl-character", "试书人", None);
    let target = entry["id"].as_str().unwrap();
    let title = entry["title"].as_str().unwrap();
    call(
        &e.ws,
        "module.set_field",
        json!({"book":e.book,"entry":target,
        "module":"mod-fields","field":"aliases","value":["青梧客"]}),
    );
    let (rail, mut cx, opened) = open(cx, &e);
    let cx = &mut cx;
    for query in ["青梧客", "qwk", "ssr"] {
        assert!(rail.read_with(cx, |r, _| {
            r.find_entries(query, &[])
                .iter()
                .any(|item| item.target.as_ref() == target)
        }));
    }
    assert!(rail.read_with(cx, |r, _| {
        r.find_entries("qwk", &[target.to_owned()]).is_empty()
    }));
    let id = rail.read_with(cx, |r, _| rail_relation(r, "RL 本家").unwrap().id.clone());
    let area = {
        cx.update(|window, cx| rail.update(cx, |r, cx| r.start_describe(&id, window, cx)));
        draw(cx);
        rail.read_with(cx, |r, _| r.describe.as_ref().unwrap().area.clone())
    };
    cx.simulate_input("同宗，见 @青梧客");
    draw(cx);
    assert!(area.read_with(cx, |a, _| {
        a.at_items()
            .iter()
            .any(|item| item.target.as_ref() == target)
    }));
    cx.simulate_keystrokes("secondary-a");
    cx.simulate_input("同宗，见 @qwk");
    draw(cx);
    let items = area.read_with(cx, |a, _| a.at_items());
    assert!(
        items.iter().any(|i| i.target.as_ref() == target),
        "{items:?}"
    );
    // Picking it (a press here) puts the name there as a link.
    let item = items
        .iter()
        .find(|i| i.target.as_ref() == target)
        .unwrap()
        .clone();
    cx.update(|window, cx| area.update(cx, |a, cx| a.pick(&item, window, cx)));
    draw(cx);
    // Enter saves (one paragraph).
    cx.simulate_keystrokes("enter");
    settle(&rail, cx);
    let stored = relation(&e, "RL 本家").unwrap()["description"].clone();
    let text = stored["text"].as_str().unwrap();
    assert_eq!(text, format!("同宗，见 {title}"));
    let start = "同宗，见 ".chars().count();
    assert!(
        stored["links"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["entry"] == target
                && l["start"] == start
                && l["end"] == start + title.chars().count()),
        "{stored}"
    );
    assert!(rail.read_with(cx, |r, _| r.describe.is_none()));

    // The display projection keeps the picked entry identity. Click routing
    // is exercised by dr-ui/tests/linked.rs and the combined native smoke.
    rail.read_with(cx, |r, _| {
        let shown =
            dr_view_relations::rail::shown_text(&rail_relation(r, "RL 本家").unwrap().description);
        assert_eq!(
            dr_view_relations::rail::link_targets(&shown)
                .into_iter()
                .collect::<Vec<_>>(),
            vec![target.to_owned()]
        );
    });
    let _ = opened;

    // The entry goes to Recently Deleted: the words read as plain text.
    call(&e.ws, "entry.trash", json!({"book": e.book, "id": target}));
    wait_for(cx, "the trashed link to read as words", |cx| {
        rail.read_with(cx, |r, _| {
            rail_relation(r, "RL 本家").is_some_and(|x| x.description.links.is_empty())
        })
    });
    call(
        &e.ws,
        "entry.restore",
        json!({"book": e.book, "id": target}),
    );
    wait_for(cx, "the link to come back", |cx| {
        rail.read_with(cx, |r, _| {
            rail_relation(r, "RL 本家").is_some_and(|x| x.description.links.len() == 1)
        })
    });
}

#[gpui::test]
fn a_written_name_becomes_a_link_when_the_description_is_saved(cx: &mut TestAppContext) {
    let e = env();
    let [a, b] = [&e.entries[0].0, &e.entries[1].0];
    pair(&e, a, b, "RL 雇佣", "directed");
    // An element: its name links by itself (`kernel-v5.md` §16 「自动链接」).
    let book = Book::load(&e.ws, &e.book).unwrap();
    let v3 = book.v3().unwrap();
    let element = v3
        .entries
        .iter()
        .find(|x| x.template.as_deref() == Some("tpl-character") && !x.title.trim().is_empty())
        .or_else(|| {
            v3.entries.iter().find(|x| {
                x.template
                    .as_deref()
                    .is_some_and(|t| t.starts_with("tpl-") && t != "tpl-chapter")
                    && !x.title.trim().is_empty()
                    && x.title.chars().count() >= 2
            })
        })
        .unwrap();
    let plan =
        e.ws.plan_entry_text_links(
            &e.book.parse().unwrap(),
            None,
            &dr_model::v3::LinkedText::plain(format!("给{}做工", element.title)),
        )
        .unwrap();
    let (rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;
    let id = rail.read_with(cx, |r, _| rail_relation(r, "RL 雇佣").unwrap().id.clone());
    cx.update(|window, cx| rail.update(cx, |r, cx| r.start_describe(&id, window, cx)));
    draw(cx);
    cx.simulate_input(&format!("给{}做工", element.title));
    cx.simulate_keystrokes("enter");
    settle(&rail, cx);
    let stored = relation(&e, "RL 雇佣").unwrap()["description"].clone();
    // What the book's own planner links is what was stored.
    assert_eq!(
        stored["links"].as_array().unwrap().len(),
        plan.links.len(),
        "{stored} vs {plan:?}"
    );
}

/// `kernel-v5.md` §16: while the author's 「自动要素链接」 is off, a
/// description's automatic links read as text; the rail follows the setting
/// at once (the shell notifies it after passing the setting on), and the
/// description is not rewritten.
#[gpui::test]
fn descriptions_follow_the_authors_setting_at_once(cx: &mut TestAppContext) {
    let e = env();
    let [a, b] = [&e.entries[0].0, &e.entries[1].0];
    pair(&e, a, b, "RL 同乡", "symmetric");
    let book = Book::load(&e.ws, &e.book).unwrap();
    let element = book
        .v3()
        .unwrap()
        .entries
        .iter()
        .find(|x| x.auto_link && x.deleted_at.is_none() && x.title.chars().count() >= 2)
        .unwrap()
        .clone();
    let kind = relation(&e, "RL 同乡").unwrap()["id"].clone();
    call(
        &e.ws,
        "relation_type.set_description",
        json!({"book": e.book, "id": kind, "description": format!("都认得{}", element.title)}),
    );
    let stored = relation(&e, "RL 同乡").unwrap()["description"].clone();
    assert_eq!(stored["links"][0]["entry"], element.id.as_str(), "{stored}");
    let (rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;
    let shown = |rail: &Entity<RelationsRail>, cx: &mut VisualTestContext| {
        rail.read_with(cx, |r, _| {
            rail_relation(r, "RL 同乡").unwrap().description.links.len()
        })
    };
    assert_eq!(shown(&rail, cx), 1);
    e.ws.set_auto_links(false);
    rail.update(cx, |r, cx| r.follow_auto_links(cx));
    wait_for(cx, "the link to read as text", |cx| shown(&rail, cx) == 0);
    assert_eq!(relation(&e, "RL 同乡").unwrap()["description"], stored);
    e.ws.set_auto_links(true);
    rail.update(cx, |r, cx| r.follow_auto_links(cx));
    wait_for(cx, "the link back", |cx| shown(&rail, cx) == 1);
}

#[gpui::test]
fn a_new_row_is_written_once_both_sides_have_an_entry(cx: &mut TestAppContext) {
    let e = env();
    let [a, b, c, d] = [
        &e.entries[0].0,
        &e.entries[1].0,
        &e.entries[2].0,
        &e.entries[3].0,
    ];
    pair(&e, a, b, "RL 求爱", "directed");
    let (rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;
    let id = rail.read_with(cx, |r, _| rail_relation(r, "RL 求爱").unwrap().id.clone());
    rail.update(cx, |r, cx| r.add_row(&id, cx));
    let key = rail.read_with(cx, |r, _| RowKey::Draft(r.drafts()[0].key));
    rail.update(cx, |r, cx| r.add_entry(&key, RelationSide::Left, c, cx));
    rail.update(cx, |r, cx| r.add_entry(&key, RelationSide::Left, d, cx));
    draw(cx);
    assert_eq!(
        relation(&e, "RL 求爱").unwrap()["rows"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // Both sides now: one explicit group, separate from the existing row.
    rail.update(cx, |r, cx| r.add_entry(&key, RelationSide::Right, b, cx));
    settle(&rail, cx);
    let rows = relation(&e, "RL 求爱").unwrap()["rows"].clone();
    assert!(rail.read_with(cx, |r, _| r.drafts().is_empty()));
    assert_eq!(rows.as_array().unwrap().len(), 2, "{rows}");
    let group = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["left"].as_array().unwrap().len() == 2)
        .unwrap();
    let mut expected = vec![c.clone(), d.clone()];
    expected.sort();
    assert_eq!(group["left"], json!(expected));
    assert_eq!(group["right"], json!([b]));
    // All of the explicit group's pairs disappear in one undo, with the
    // pre-existing a → b row intact.
    e.ws.undo_in(&Actor::User, &e.book, None).unwrap().unwrap();
    let rows = relation(&e, "RL 求爱").unwrap()["rows"].clone();
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["left"], json!([a]));
    assert_eq!(rows[0]["right"], json!([b]));
}

#[gpui::test]
fn a_long_name_stays_in_its_side_of_the_row(cx: &mut TestAppContext) {
    let e = env();
    let [(a, _), (b, _)] = [&e.entries[0], &e.entries[1]];
    // Names far wider than half of a 360 pt rail, Latin and CJK.
    let long_left = "Lady Catherine de Bourgh of Rosings Park in the County of Kent";
    let long_right = "格雷斯丘奇街上加德纳先生和加德纳太太带着四个孩子住了许多年的那一幢房子";
    for (entry, title) in [(a, long_left), (b, long_right)] {
        call(
            &e.ws,
            "entry.update",
            json!({"book": e.book, "id": entry, "title": title}),
        );
    }
    let row = pair(&e, a, b, "RL 长名字", "directed")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (_rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;
    draw(cx);
    let bounds = |cx: &mut VisualTestContext, what: &str| {
        cx.debug_bounds(Box::leak(what.to_owned().into_boxed_str()))
            .unwrap_or_else(|| panic!("no {what} on screen"))
    };
    let left = bounds(cx, &format!("relations-row-{row}-{a}-chip"));
    let arrow = bounds(cx, &format!("relations-row-{row}-arrow"));
    let right = bounds(cx, &format!("relations-row-{row}-{b}-chip"));
    assert!(
        left.size.width > px(40.0),
        "the left name still shows: {left:?}"
    );
    assert!(
        right.size.width > px(40.0),
        "the right name still shows: {right:?}"
    );
    assert!(
        left.right() <= arrow.left(),
        "the left name ends before the arrow: {left:?} {arrow:?}"
    );
    assert!(
        arrow.right() <= right.left(),
        "the right name starts after the arrow: {arrow:?} {right:?}"
    );
    assert!(
        right.right() <= px(360.0),
        "the right name stays in the rail: {right:?}"
    );
    // One line each: the row did not grow to hold the names.
    assert_eq!(left.size.height, px(24.0));
    assert_eq!(right.size.height, px(24.0));
}

#[gpui::test]
fn names_go_out_of_a_row_and_the_last_row_takes_the_card(cx: &mut TestAppContext) {
    let e = env();
    let [a, b, c] = [&e.entries[0].0, &e.entries[1].0, &e.entries[2].0];
    pair(&e, a, b, "RL 住在", "directed");
    let row = pair(&e, a, c, "RL 住在", "directed")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;
    let key = RowKey::Stored(row.clone());
    // a → b, c: c out.
    rail.update(cx, |r, cx| r.remove_entry(&key, c, cx));
    settle(&rail, cx);
    let rows = relation(&e, "RL 住在").unwrap()["rows"].clone();
    assert_eq!(rows[0]["right"], json!([b]));
    // An added name and the row's bin.
    rail.update(cx, |r, cx| r.add_entry(&key, RelationSide::Right, c, cx));
    settle(&rail, cx);
    assert_eq!(relation(&e, "RL 住在").unwrap()["pair_count"], 2);
    rail.update(cx, |r, cx| r.delete_row(&key, cx));
    settle(&rail, cx);
    assert!(
        relation(&e, "RL 住在").is_none(),
        "the last row took the relation"
    );
    assert!(rail.read_with(cx, |r, _| {
        r.cards()
            .iter()
            .all(|c| c.relation.as_ref().is_none_or(|x| x.name != "RL 住在"))
    }));
    // One undo step: the row and the relation come back.
    e.ws.undo_in(&Actor::User, &e.book, None).unwrap().unwrap();
    assert!(relation(&e, "RL 住在").is_some());
}

#[gpui::test]
fn a_new_card_is_named_then_filled_and_an_empty_one_goes(cx: &mut TestAppContext) {
    let e = env();
    let [a, b] = [&e.entries[0].0, &e.entries[1].0];
    let (rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;
    let shown = rail.read_with(cx, |r, _| r.cards().len());
    // Named nothing: no relation.
    cx.update(|window, cx| rail.update(cx, |r, cx| r.new_card(window, cx)));
    draw(cx);
    assert_eq!(rail.read_with(cx, |r, _| r.cards().len()), shown + 1);
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert_eq!(rail.read_with(cx, |r, _| r.cards().len()), shown);
    // Named: one-way, its draft row filled.
    cx.update(|window, cx| rail.update(cx, |r, cx| r.new_card(window, cx)));
    draw(cx);
    cx.simulate_input("RL 师徒");
    cx.simulate_keystrokes("enter");
    settle(&rail, cx);
    let made = relation(&e, "RL 师徒").unwrap();
    assert_eq!(made["direction"], "directed");
    let key = rail.read_with(cx, |r, _| {
        let d = &r.drafts()[0];
        assert_eq!(d.relation.as_deref(), made["id"].as_str());
        RowKey::Draft(d.key)
    });
    rail.update(cx, |r, cx| r.add_entry(&key, RelationSide::Left, a, cx));
    rail.update(cx, |r, cx| r.add_entry(&key, RelationSide::Right, b, cx));
    settle(&rail, cx);
    assert_eq!(relation(&e, "RL 师徒").unwrap()["pair_count"], 1);
    // The newest card is on top.
    assert_eq!(
        rail.read_with(cx, |r, _| r.cards()[0]
            .relation
            .as_ref()
            .unwrap()
            .name
            .clone()),
        "RL 师徒"
    );

    // A named card whose draft is binned before it is filled goes.
    cx.update(|window, cx| rail.update(cx, |r, cx| r.new_card(window, cx)));
    draw(cx);
    cx.simulate_input("RL 空");
    cx.simulate_keystrokes("enter");
    settle(&rail, cx);
    assert!(relation(&e, "RL 空").is_some());
    let key = rail.read_with(cx, |r, _| RowKey::Draft(r.drafts()[0].key));
    rail.update(cx, |r, cx| r.delete_row(&key, cx));
    settle(&rail, cx);
    assert!(relation(&e, "RL 空").is_none());
}

#[gpui::test]
fn current_keeps_the_rows_of_the_page_entry(cx: &mut TestAppContext) {
    let e = env();
    let [a, b, c, d] = [
        &e.entries[0].0,
        &e.entries[1].0,
        &e.entries[2].0,
        &e.entries[3].0,
    ];
    pair(&e, a, b, "RL 冤家", "symmetric");
    pair(&e, c, d, "RL 本家", "symmetric");
    let (rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;
    rail.update(cx, |r, cx| {
        r.set_front(
            Some(Target::Entry {
                id: a.parse().unwrap(),
                module: None,
            }),
            cx,
        );
        r.set_current_only(true, cx);
    });
    wait_for(cx, "the page's entries", |cx| {
        rail.read_with(cx, |r, _| r.page.is_some())
    });
    let names: Vec<String> = rail.read_with(cx, |r, _| {
        r.cards()
            .iter()
            .filter_map(|c| c.relation.as_ref().map(|x| x.name.clone()))
            .collect()
    });
    assert!(names.contains(&"RL 冤家".to_owned()), "{names:?}");
    assert!(!names.contains(&"RL 本家".to_owned()), "{names:?}");
    rail.update(cx, |r, cx| r.set_current_only(false, cx));
    let all = rail.read_with(cx, |r, _| r.cards().len());
    assert!(all > names.len());
}

/// TRL-037: a row made here is seen, whatever is on hides it: 「当前」 or a
/// search goes off for it. A search or a page with no relation says so.
#[gpui::test]
fn a_new_row_the_filter_would_hide_turns_the_filter_off(cx: &mut TestAppContext) {
    let e = env();
    let [a, b, c, d] = [
        &e.entries[0].0,
        &e.entries[1].0,
        &e.entries[2].0,
        &e.entries[3].0,
    ];
    pair(&e, a, b, "RL 冤家", "symmetric");
    let (rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;
    let id = rail.read_with(cx, |r, _| rail_relation(r, "RL 冤家").unwrap().id.clone());
    rail.update(cx, |r, cx| r.set_filter_query("没有这个名字", cx));
    draw(cx);
    assert!(cx.debug_bounds("relations-nothing").is_some());
    rail.update(cx, |r, cx| {
        r.set_filter_query("", cx);
        r.set_front(
            Some(Target::Entry {
                id: a.parse().unwrap(),
                module: None,
            }),
            cx,
        );
        r.set_current_only(true, cx);
    });
    wait_for(cx, "the page's entries", |cx| {
        rail.read_with(cx, |r, _| r.page.is_some())
    });
    assert!(cx.debug_bounds("relations-nothing").is_none());
    let key = rail.update(cx, |r, cx| {
        r.add_row(&id, cx);
        let key = r.drafts().last().unwrap().key;
        r.add_entry(&RowKey::Draft(key), RelationSide::Left, c, cx);
        r.add_entry(&RowKey::Draft(key), RelationSide::Right, d, cx);
        key
    });
    wait_for(cx, "the new row in sight", |cx| {
        rail.read_with(cx, |r, _| {
            let mut rows = r.cards().into_iter().flat_map(|card| card.rows);
            r.drafts().iter().all(|d| d.key != key) && rows.any(|row| row.left.contains(c))
        })
    });
    assert!(!rail.read_with(cx, |r, _| r.current_only()));
}

/// TRL-035: nothing is offered as its own other side; a row that cannot be
/// turned round says which one already says it; a relation deleted elsewhere
/// says so in the row being made, and its card goes with that row.
#[gpui::test]
fn what_a_row_refuses_is_said(cx: &mut TestAppContext) {
    let e = env();
    let [(a, a_title), (b, b_title)] = [&e.entries[0], &e.entries[1]];
    let there = pair(&e, a, b, "RL 单向", "directed")["id"].clone();
    let back = pair(&e, b, a, "RL 单向", "directed")["id"].clone();
    let (there, back) = (there.as_str().unwrap(), back.as_str().unwrap());
    let (rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;
    let id = rail.read_with(cx, |r, _| rail_relation(r, "RL 单向").unwrap().id.clone());

    let row = RowKey::Stored(there.to_owned());
    rail.update(cx, |r, cx| r.swap_row(&row, cx));
    wait_for(cx, "the row that says it flashes", |cx| {
        rail.read_with(cx, |r, _| r.flashing() == Some(back))
    });
    let said: &'static str = format!("relations-row-{there}-duplicate").leak();
    assert!(cx.debug_bounds(said).is_some(), "{b_title} → {a_title}");

    let draft = rail.update(cx, |r, cx| {
        r.add_row(&id, cx);
        let draft = RowKey::Draft(r.drafts()[0].key);
        r.add_entry(&draft, RelationSide::Left, a, cx);
        draft
    });
    cx.update(|window, cx| {
        rail.update(cx, |r, cx| {
            let anchor = gpui::Bounds::default();
            r.open_picker(draft.clone(), &id, RelationSide::Right, anchor, window, cx);
            assert!(!r.picker_items().is_empty());
            assert!(
                r.picker_items().iter().all(|i| i.target != a.as_str()),
                "not itself"
            );
            r.close_picker(cx);
        })
    });

    call(
        &e.ws,
        "relation_type.delete",
        json!({"book":e.book,"id":id}),
    );
    wait_for(cx, "the row says its relation is gone", |cx| {
        cx.debug_bounds("relations-draft-1-gone").is_some()
    });
    rail.update(cx, |r, cx| r.delete_row(&draft, cx));
    draw(cx);
    let shown = rail.read_with(cx, |r, _| r.cards());
    assert!(
        shown
            .iter()
            .all(|card| card.relation.as_ref().is_none_or(|r| r.id != id)),
        "and its card goes with the row"
    );
}

#[gpui::test]
fn the_row_under_the_pointer_is_offered_to_the_prose(cx: &mut TestAppContext) {
    let e = env();
    let [a, b] = [&e.entries[0].0, &e.entries[1].0];
    let row = pair(&e, a, b, "RL 欺辱", "directed")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;
    rail.update(cx, |r, cx| {
        r.set_hover(Some(RowKey::Stored(row.clone())), cx)
    });
    let hot = cx
        .update(|_, cx| dr_shell::relations::rail_hover(cx))
        .unwrap();
    assert_eq!(hot.row, row);
    assert_eq!(hot.name, "RL 欺辱");
    assert!(hot.directed);
    assert_eq!((hot.left, hot.right), (vec![a.clone()], vec![b.clone()]));
    rail.update(cx, |r, cx| r.set_hover(None, cx));
    assert!(
        cx.update(|_, cx| dr_shell::relations::rail_hover(cx))
            .is_none()
    );
}

#[gpui::test]
fn a_write_from_elsewhere_shows_in_the_rail(cx: &mut TestAppContext) {
    let e = env();
    let [a, b] = [&e.entries[0].0, &e.entries[1].0];
    let (rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;
    // The Agent's own commands, not the rail's.
    e.ws.call(
        &Actor::Agent {
            session: "rl-test".into(),
            turn: 1,
            call: "call-1".into(),
        },
        "relation_row.create_pair",
        json!({"book": e.book, "left": a, "right": b, "new_type": {"name": "RL Agent 写的"}}),
    )
    .unwrap();
    wait_for(cx, "the Agent's relation", |cx| {
        rail.read_with(cx, |r, _| rail_relation(r, "RL Agent 写的").is_some())
    });
}

#[gpui::test]
fn reveal_relation_row_opens_the_rail_on_the_row(cx: &mut TestAppContext) {
    let e = env();
    let [a, b] = [&e.entries[0].0, &e.entries[1].0];
    let row = pair(&e, a, b, "RL 冤家", "symmetric")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    init(
        cx,
        Services {
            library: Some(e.ws.clone()),
            book: Some(e.book.clone()),
            ..Default::default()
        },
    );
    cx.update(dr_view_relations::init);
    let (shell, cx) = cx.add_window_view(Shell::new);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1400.), px(900.)));
    wait_for(cx, "the book", |cx| {
        shell.read_with(cx, |ws, _| ws.book.id == e.book)
    });
    cx.update(|window, cx| {
        window.dispatch_action(
            Box::new(dr_shell::actions::RevealRelationRow { row: row.clone() }),
            cx,
        )
    });
    wait_for(cx, "the rail on the row", |cx| {
        let (open, tab) =
            shell.read_with(cx, |ws, _| (ws.right.open, ws.right.panes.focused_tab()));
        open && tab == dr_shell::workspace::RightTab::Relations
            && cx
                .update(|_, cx| open_rails(cx))
                .iter()
                .any(|r| r.read_with(cx, |rail, _| rail.flashing() == Some(row.as_str())))
    });
    assert!(
        cx.update(|_, cx| dr_shell::relations::pending_reveal(&e.book, cx))
            .is_none()
    );
    let rail = cx
        .update(|_, cx| open_rails(cx))
        .into_iter()
        .next()
        .unwrap();
    rail.update(cx, |r, cx| {
        r.set_hover(Some(RowKey::Stored(row.clone())), cx)
    });
    assert!(
        cx.update(|_, cx| dr_shell::relations::rail_hover(cx))
            .is_some()
    );
    shell.update(cx, |ws, cx| {
        ws.right.open = false;
        cx.notify();
    });
    draw(cx);
    assert!(
        cx.update(|_, cx| dr_shell::relations::rail_hover(cx))
            .is_none()
    );
    shell.update(cx, |ws, cx| {
        ws.right.open = true;
        cx.notify();
    });
    draw(cx);
    rail.update(cx, |r, cx| r.set_hover(Some(RowKey::Stored(row)), cx));
    shell.update(cx, |ws, cx| {
        for pane in &mut ws.right.panes.panes {
            pane.tab = dr_shell::workspace::RightTab::Review;
        }
        cx.notify();
    });
    draw(cx);
    assert!(
        cx.update(|_, cx| dr_shell::relations::rail_hover(cx))
            .is_none()
    );
    // A change that could not be stored is said (TRL-049): here the row was
    // changed elsewhere since the rail read it.
    let row = relation(&e, "RL 冤家").unwrap()["rows"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(shell.read_with(cx, |ws, _| ws.toast.is_none()));
    remote_row_change(&e, &row, "right", &e.entries[2].0);
    rail.update(cx, |r, cx| r.delete_row(&RowKey::Stored(row), cx));
    wait_for(cx, "the notice", |cx| {
        shell.read_with(cx, |ws, _| {
            ws.toast
                .as_ref()
                .is_some_and(|t| t.text.as_ref() == "保存未完成，请重试。")
        })
    });
    // An old frame's callback cannot open the same synthetic id in a
    // different library, nor can an old rail write back to the released one.
    let stale_open = rail.update(cx, |r, cx| r.entry_opener(cx));
    let other = env();
    let before = shell.read_with(cx, |ws, _| ws.nav.current().cloned());
    shell.update(cx, |ws, cx| {
        ws.library = Some(other.ws.clone());
        cx.notify();
    });
    cx.update(|window, cx| stale_open(a, window, cx));
    assert_eq!(
        shell.read_with(cx, |ws, _| ws.nav.current().cloned()),
        before
    );
    let id = relation(&e, "RL 冤家").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    rail.update(cx, |r, cx| r.toggle_direction(&id, cx));
    draw(cx);
    assert_eq!(relation(&e, "RL 冤家").unwrap()["direction"], "symmetric");
}

fn sync_book(from: &Workspace, to: &Workspace, book: &str) {
    let doc = format!("book:{book}");
    let bytes = from
        .library()
        .load_copy(&doc)
        .unwrap()
        .export(loro::ExportMode::all_updates())
        .unwrap();
    to.import_remote(&doc, Some(("book", book)), bytes, &Actor::Sync)
        .unwrap();
}

#[gpui::test]
fn a_duplicate_pair_explains_and_reveals_its_row_then_the_draft_can_be_corrected(
    cx: &mut TestAppContext,
) {
    let e = env();
    let [(a, a_title), (b, b_title), (c, _)] = [&e.entries[0], &e.entries[1], &e.entries[2]];
    let row = pair(&e, a, b, "RL 草稿", "symmetric")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;
    let id = rail.read_with(cx, |r, _| rail_relation(r, "RL 草稿").unwrap().id.clone());
    rail.update(cx, |r, cx| r.add_row(&id, cx));
    let key = rail.read_with(cx, |r, _| r.drafts()[0].key);
    // A symmetric duplicate is caught even in the opposite order.
    rail.update(cx, |r, cx| {
        let key = RowKey::Draft(key);
        r.add_entry(&key, RelationSide::Left, b, cx);
        r.add_entry(&key, RelationSide::Right, a, cx);
        let d = &r.drafts()[0];
        assert!(!d.pending && !d.failed);
        assert_eq!(
            (d.left.as_slice(), d.right.as_slice()),
            ([b.clone()].as_slice(), [a.clone()].as_slice())
        );
        let overlap = d.duplicate.as_ref().unwrap();
        assert_eq!((&overlap.left, &overlap.right, &overlap.row), (b, a, &row));
    });
    wait_for(cx, "the overlapping row flashes", |cx| {
        rail.read_with(cx, |r, _| r.flashing() == Some(row.as_str()))
    });
    assert_eq!(relation(&e, "RL 草稿").unwrap()["pair_count"], 1);
    assert_eq!(key, 1);
    assert!(cx.debug_bounds("relations-draft-1-duplicate").is_some());
    let why = format!("「{b_title} ↔ {a_title}」已经在另一行里。");
    cx.update(|_, cx| {
        let got = dr_shell::strings::tf(
            cx,
            dr_i18n::keys::v5_relations::DUPLICATE_PAIR,
            &[("pair", &format!("{b_title} ↔ {a_title}"))],
        );
        assert_eq!(got.as_ref(), why);
    });
    rail.update(cx, |r, cx| {
        let draft = RowKey::Draft(key);
        r.remove_entry(&draft, a, cx);
        assert!(
            r.drafts()[0].right.is_empty(),
            "correcting a duplicate keeps the draft"
        );
        assert!(r.drafts()[0].duplicate.is_none());
        r.add_entry(&draft, RelationSide::Right, c, cx);
        r.retry_draft(key, cx);
        r.remove_entry(&draft, b, cx);
        r.delete_row(&draft, cx);
        assert!(r.drafts()[0].pending);
        assert_eq!(r.drafts()[0].left, vec![b.clone()]);
    });
    settle(&rail, cx);
    assert!(rail.read_with(cx, |r, _| r.drafts().is_empty()));
    assert_eq!(relation(&e, "RL 草稿").unwrap()["pair_count"], 2);
    e.ws.undo_in(&Actor::User, &e.book, None).unwrap().unwrap();
    assert_eq!(relation(&e, "RL 草稿").unwrap()["pair_count"], 1);
}

#[gpui::test]
fn remote_changes_refresh_labels_rows_and_clear_the_hover(cx: &mut TestAppContext) {
    let e = env();
    let [a, b] = [&e.entries[0].0, &e.entries[1].0];
    let row = pair(&e, a, b, "RL 远端", "directed")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let remote_dir = tempfile::tempdir().unwrap();
    let remote = Workspace::open_dir(remote_dir.path(), "0.2.0-dev").unwrap();
    sync_book(&e.ws, &remote, &e.book);
    let (rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;
    rail.update(cx, |r, cx| {
        r.set_hover(Some(RowKey::Stored(row.clone())), cx)
    });
    let id = relation(&e, "RL 远端").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    call(
        &remote,
        "relation_type.rename",
        json!({"book":e.book,"id":id,"name":"RL 远端改名"}),
    );
    call(
        &remote,
        "entry.update",
        json!({"book":e.book,"id":b,"title":"RL 远端条目"}),
    );
    sync_book(&remote, &e.ws, &e.book);
    wait_for(cx, "remote relation and entry names", |cx| {
        rail.read_with(cx, |r, _| {
            rail_relation(r, "RL 远端改名").is_some()
                && r.entry_look(b).is_some_and(|e| e.title == "RL 远端条目")
        })
    });
    assert_eq!(
        cx.update(|_, cx| dr_shell::relations::rail_hover(cx))
            .unwrap()
            .name,
        "RL 远端改名"
    );
    call(
        &remote,
        "relation_row.delete",
        json!({"book":e.book,"id":row}),
    );
    sync_book(&remote, &e.ws, &e.book);
    wait_for(cx, "remote deletion clears hover", |cx| {
        cx.update(|_, cx| dr_shell::relations::rail_hover(cx))
            .is_none()
    });
    assert!(rail.read_with(cx, |r, _| rail_relation(r, "RL 远端改名").is_none()));
}

#[gpui::test]
fn switching_books_discards_old_callbacks_and_hover(cx: &mut TestAppContext) {
    let e = env();
    let row = pair(&e, &e.entries[0].0, &e.entries[1].0, "RL 换书", "directed")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let other = call(&e.ws, "project.create", json!({"name":"RL 另一书"}))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;
    let book = Rc::new(Book::load(&e.ws, &other).unwrap());
    cx.update(|window, cx| {
        rail.update(cx, |r, cx| {
            r.set_hover(Some(RowKey::Stored(row)), cx);
            r.new_card(window, cx);
            r.rename
                .as_ref()
                .unwrap()
                .field
                .update(cx, |f, cx| f.set_text("RL 旧书异步", cx));
            r.commit_rename(window, cx);
            r.set_book(book, cx);
            r.new_card(window, cx);
            r.rename
                .as_ref()
                .unwrap()
                .field
                .update(cx, |f, cx| f.set_text("RL 新书草稿", cx));
        })
    });
    wait_for(cx, "old write complete", |_| {
        relation(&e, "RL 旧书异步").is_some()
    });
    settle(&rail, cx);
    assert!(
        cx.update(|_, cx| dr_shell::relations::rail_hover(cx))
            .is_none()
    );
    assert_eq!(
        rail.read_with(cx, |r, cx| r.rename.as_ref().unwrap().field.read(cx).text()),
        "RL 新书草稿"
    );
    assert_eq!(rail.read_with(cx, |r, _| r.book().id.clone()), other);
    assert!(rail.read_with(cx, |r, _| rail_relation(r, "RL 旧书异步").is_none()));
}

#[gpui::test]
fn current_tracks_entry_links_from_the_pages_prose(cx: &mut TestAppContext) {
    let e = env();
    let doc =
        e.ws.library()
            .docs(Some(&e.book), None)
            .unwrap()
            .into_iter()
            .find(|d| d.kind == "body")
            .unwrap()
            .doc_id;
    let dr_model::DocId::Body(body) = doc.parse().unwrap() else {
        unreachable!()
    };
    let a = body.entry().to_string();
    let refs = e.ws.library().references_from_entry(&a).unwrap();
    // `prose.link` links the author's way (`manual`): the link counts
    // whatever its entry's own 「自动链接」 says (`kernel-v5.md` §16), so
    // `b` is one whose switch is off.
    let on =
        |id: &str| call(&e.ws, "entry.get", json!({"book": e.book, "id": id}))["auto_link"] == true;
    let others: Vec<_> = e
        .entries
        .iter()
        .filter(|(id, _)| id != &a && !refs.iter().any(|r| &r.target_id == id))
        .map(|(id, _)| id.clone())
        .collect();
    let b = others.iter().find(|id| !on(id)).unwrap();
    let c = others.iter().find(|id| *id != b).unwrap();
    pair(&e, b, c, "RL 正文链接", "directed");
    let (rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;
    rail.update(cx, |r, cx| {
        r.set_front(
            Some(Target::Entry {
                id: a.parse().unwrap(),
                module: None,
            }),
            cx,
        );
        r.set_current_only(true, cx);
    });
    wait_for(cx, "initial page set", |cx| {
        rail.read_with(cx, |r, _| r.page.is_some())
    });
    assert!(!rail.read_with(cx, |r, _| {
        r.cards()
            .iter()
            .any(|r| r.relation.as_ref().is_some_and(|r| r.name == "RL 正文链接"))
    }));
    let session = e.ws.prose_session(&doc).unwrap();
    let reader = session.reader();
    let anchor = reader.view().anchor(0..1).unwrap().encode();
    call(
        &e.ws,
        "prose.link",
        json!({"links":[{"doc":doc,"anchors":[dr_workspace::dto::AnchorBytes::from(&anchor)],"target":{"kind":"entry","id":b}}]}),
    );
    wait_for(cx, "page link index refresh", |cx| {
        rail.read_with(cx, |r, _| {
            r.cards()
                .iter()
                .any(|r| r.relation.as_ref().is_some_and(|r| r.name == "RL 正文链接"))
        })
    });
}

#[gpui::test]
fn current_whole_book_scope_follows_attached_entries(cx: &mut TestAppContext) {
    let e = env();
    let host = dr_testkit::seed::acceptance::novel_entry(
        &e.ws,
        &e.book,
        "tpl-storyline",
        "RL 收纳范围",
        None,
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let [a, b] = [&e.entries[0].0, &e.entries[1].0];
    pair(&e, a, b, "RL 收纳关系", "directed");
    let (rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;
    rail.update(cx, |r, cx| {
        r.set_front(Some(Target::Book(host.parse().unwrap())), cx);
        r.set_current_only(true, cx);
    });
    wait_for(cx, "whole book scope", |cx| {
        rail.read_with(cx, |r, _| r.page.is_some())
    });
    assert!(!rail.read_with(cx, |r, _| {
        r.cards()
            .iter()
            .any(|r| r.relation.as_ref().is_some_and(|r| r.name == "RL 收纳关系"))
    }));
    call(
        &e.ws,
        "membership.add",
        json!({"book":e.book,"host":host,"member":a}),
    );
    wait_for(
        cx,
        "attached entry visible in whole-book current scope",
        |cx| {
            rail.read_with(cx, |r, _| {
                r.cards()
                    .iter()
                    .any(|r| r.relation.as_ref().is_some_and(|r| r.name == "RL 收纳关系"))
            })
        },
    );
}

#[gpui::test]
fn a_remote_name_change_keeps_the_local_name_draft_until_explicit_retry(cx: &mut TestAppContext) {
    let e = env();
    pair(&e, &e.entries[0].0, &e.entries[1].0, "RL 原名", "directed");
    let id = relation(&e, "RL 原名").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let remote_dir = tempfile::tempdir().unwrap();
    let remote = Workspace::open_dir(remote_dir.path(), "0.2.0-dev").unwrap();
    sync_book(&e.ws, &remote, &e.book);
    let (rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;
    cx.update(|window, cx| {
        rail.update(cx, |r, cx| {
            r.start_rename(Some(id.clone()), window, cx);
            r.rename
                .as_ref()
                .unwrap()
                .field
                .update(cx, |f, cx| f.set_text("RL 本地名字", cx));
        })
    });
    call(
        &remote,
        "relation_type.rename",
        json!({"book":e.book,"id":id,"name":"RL 远端名字"}),
    );
    sync_book(&remote, &e.ws, &e.book);
    wait_for(cx, "remote name shown while editing", |cx| {
        rail.read_with(cx, |r, _| rail_relation(r, "RL 远端名字").is_some())
    });
    cx.update(|window, cx| rail.update(cx, |r, cx| r.commit_rename(window, cx)));
    wait_for(cx, "name conflict", |cx| {
        rail.read_with(cx, |r, _| r.rename.as_ref().is_some_and(|d| d.failed))
    });
    assert_eq!(relation(&e, "RL 远端名字").unwrap()["id"], id);
    assert_eq!(
        rail.read_with(cx, |r, cx| r.rename.as_ref().unwrap().field.read(cx).text()),
        "RL 本地名字"
    );
    settle(&rail, cx);
    cx.update(|window, cx| rail.update(cx, |r, cx| r.retry(window, cx)));
    settle(&rail, cx);
    assert_eq!(relation(&e, "RL 本地名字").unwrap()["id"], id);
    assert!(rail.read_with(cx, |r, _| r.rename.is_none()));
}

#[gpui::test]
fn a_remote_description_change_keeps_the_local_linked_draft(cx: &mut TestAppContext) {
    let e = env();
    pair(
        &e,
        &e.entries[0].0,
        &e.entries[1].0,
        "RL 描述并发",
        "directed",
    );
    let id = relation(&e, "RL 描述并发").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let remote_dir = tempfile::tempdir().unwrap();
    let remote = Workspace::open_dir(remote_dir.path(), "0.2.0-dev").unwrap();
    sync_book(&e.ws, &remote, &e.book);
    let (rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;
    cx.update(|window, cx| {
        rail.update(cx, |r, cx| {
            r.start_describe(&id, window, cx);
            r.describe
                .as_ref()
                .unwrap()
                .area
                .update(cx, |a, cx| a.set_text("本地描述", cx));
        })
    });
    call(
        &remote,
        "relation_type.set_description",
        json!({"book":e.book,"id":id,"description":"远端描述"}),
    );
    sync_book(&remote, &e.ws, &e.book);
    wait_for(cx, "remote description shown", |cx| {
        rail.read_with(cx, |r, _| {
            rail_relation(r, "RL 描述并发").is_some_and(|r| r.description.text == "远端描述")
        })
    });
    rail.update(cx, |r, cx| r.commit_describe(cx));
    wait_for(cx, "description conflict", |cx| {
        rail.read_with(cx, |r, _| r.describe.as_ref().is_some_and(|d| d.failed))
    });
    assert_eq!(
        relation(&e, "RL 描述并发").unwrap()["description"]["text"],
        "远端描述"
    );
    assert_eq!(
        rail.read_with(cx, |r, cx| r
            .describe
            .as_ref()
            .unwrap()
            .area
            .read(cx)
            .draft()
            .text
            .clone()),
        "本地描述"
    );
}

#[gpui::test]
fn deleting_a_last_draft_cannot_delete_an_unseen_remote_row(cx: &mut TestAppContext) {
    let e = env();
    let id = call(
        &e.ws,
        "relation_type.create",
        json!({"book":e.book,"name":"RL 空卡并发","direction":"directed"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let remote_dir = tempfile::tempdir().unwrap();
    let remote = Workspace::open_dir(remote_dir.path(), "0.2.0-dev").unwrap();
    sync_book(&e.ws, &remote, &e.book);
    let (rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;
    rail.update(cx, |r, cx| r.add_row(&id, cx));
    let key = rail.read_with(cx, |r, _| r.drafts()[0].key);
    let remote_row = call(
        &remote,
        "relation_row.create_pair",
        json!({"book":e.book,"relation_type":id,"left":e.entries[0].0,"right":e.entries[1].0}),
    )["id"]
        .clone();
    sync_book(&remote, &e.ws, &e.book);
    // Do not pump the event loop between the import and this old frame's bin.
    rail.update(cx, |r, cx| {
        assert!(rail_relation(r, "RL 空卡并发").unwrap().rows.is_empty());
        r.delete_row(&RowKey::Draft(key), cx);
        assert!(r.drafts()[0].pending);
    });
    wait_for(cx, "empty-card conflict", |cx| {
        rail.read_with(cx, |r, _| {
            r.drafts().iter().any(|d| d.key == key && d.failed)
        })
    });
    assert_eq!(
        relation(&e, "RL 空卡并发").unwrap()["rows"][0]["id"],
        remote_row
    );
    settle(&rail, cx);
    // Once that row is shown, retry only discards the local empty draft.
    rail.update(cx, |r, cx| r.retry_draft(key, cx));
    settle(&rail, cx);
    assert!(rail.read_with(cx, |r, _| r.drafts().is_empty()));
    assert_eq!(
        relation(&e, "RL 空卡并发").unwrap()["rows"][0]["id"],
        remote_row
    );
}

#[gpui::test]
fn a_new_card_cannot_be_binned_while_its_name_is_pending(cx: &mut TestAppContext) {
    let e = env();
    let (rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;
    // One foreground update holds the deterministic background executor before
    // it can start the accepted command. Exercise the bin in that pending gap.
    cx.update(|window, cx| {
        rail.update(cx, |r, cx| {
            r.new_card(window, cx);
            r.rename
                .as_ref()
                .unwrap()
                .field
                .update(cx, |f, cx| f.set_text("RL 保存中", cx));
            let key = RowKey::Draft(r.drafts()[0].key);
            r.commit_rename(window, cx);
            assert!(r.rename.as_ref().unwrap().pending);
            assert!(relation(&e, "RL 保存中").is_none());
            r.delete_row(&key, cx);
            assert_eq!(r.drafts().len(), 1);
            assert!(r.rename.as_ref().unwrap().pending);
        })
    });
    settle(&rail, cx);
    let id = relation(&e, "RL 保存中").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        rail.read_with(cx, |r, _| r.drafts()[0].relation.clone()),
        Some(id)
    );
}

fn remote_row_change(e: &Env, row: &str, side: &str, entry: &str) {
    let remote_dir = tempfile::tempdir().unwrap();
    let remote = Workspace::open_dir(remote_dir.path(), "0.2.0-dev").unwrap();
    sync_book(&e.ws, &remote, &e.book);
    call(
        &remote,
        "relation_row.add_entry",
        json!({"book":e.book,"id":row,"side":side,"entry":entry}),
    );
    sync_book(&remote, &e.ws, &e.book);
}

#[gpui::test]
fn adding_a_member_merges_a_remote_addition_on_the_same_side(cx: &mut TestAppContext) {
    let e = env();
    let [a, b, c, d] = [
        &e.entries[0].0,
        &e.entries[1].0,
        &e.entries[2].0,
        &e.entries[3].0,
    ];
    let row = pair(&e, a, b, "RL 同侧并发", "directed")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;
    remote_row_change(&e, &row, "left", c);
    rail.update(cx, |r, cx| {
        r.add_entry(&RowKey::Stored(row), RelationSide::Left, d, cx)
    });
    settle(&rail, cx);
    let value = relation(&e, "RL 同侧并发").unwrap();
    assert_eq!(value["pair_count"], 3);
    let left = value["rows"][0]["left"].as_array().unwrap();
    assert!(left.contains(&json!(a)) && left.contains(&json!(c)) && left.contains(&json!(d)));
}

#[gpui::test]
fn adding_a_member_refuses_an_unseen_opposite_side(cx: &mut TestAppContext) {
    let e = env();
    let [a, b, c, d] = [
        &e.entries[0].0,
        &e.entries[1].0,
        &e.entries[2].0,
        &e.entries[3].0,
    ];
    let row = pair(&e, a, b, "RL 对侧并发", "directed")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;
    remote_row_change(&e, &row, "right", c);
    rail.update(cx, |r, cx| {
        r.add_entry(&RowKey::Stored(row), RelationSide::Left, d, cx)
    });
    settle(&rail, cx);
    let value = relation(&e, "RL 对侧并发").unwrap();
    assert_eq!(value["pair_count"], 2);
    assert_eq!(value["rows"][0]["left"], json!([a]));
}

#[gpui::test]
fn deleting_a_row_refuses_unseen_remote_members(cx: &mut TestAppContext) {
    let e = env();
    let [a, b, c] = [&e.entries[0].0, &e.entries[1].0, &e.entries[2].0];
    let row = pair(&e, a, b, "RL 删行并发", "directed")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;
    remote_row_change(&e, &row, "left", c);
    rail.update(cx, |r, cx| r.delete_row(&RowKey::Stored(row), cx));
    settle(&rail, cx);
    assert_eq!(relation(&e, "RL 删行并发").unwrap()["pair_count"], 2);
}

#[gpui::test]
fn removing_a_member_refuses_unseen_remote_pairs(cx: &mut TestAppContext) {
    let e = env();
    let [a, b, c] = [&e.entries[0].0, &e.entries[1].0, &e.entries[2].0];
    let row = pair(&e, a, b, "RL 移出并发", "directed")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;
    remote_row_change(&e, &row, "right", c);
    rail.update(cx, |r, cx| r.remove_entry(&RowKey::Stored(row), a, cx));
    settle(&rail, cx);
    assert_eq!(relation(&e, "RL 移出并发").unwrap()["pair_count"], 2);
}

#[gpui::test]
fn search_filter_matches_relations_and_entries_and_swap_preserves_sole_directed_type(
    cx: &mut TestAppContext,
) {
    let e = env();
    let [(a, a_title), (b, _), (c, _)] = [&e.entries[0], &e.entries[1], &e.entries[2]];
    let row = pair(&e, a, b, "RL 追捕", "directed")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    pair(&e, b, c, "RL 同行", "symmetric");
    let (rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;

    // Filter by relation name.
    rail.update(cx, |r, cx| r.set_filter_query("追捕", cx));
    let names: Vec<String> = rail.read_with(cx, |r, _| {
        r.cards()
            .iter()
            .filter_map(|c| c.relation.as_ref().map(|x| x.name.clone()))
            .collect()
    });
    assert_eq!(names, vec!["RL 追捕".to_owned()]);

    // Filter by entry title.
    rail.update(cx, |r, cx| r.set_filter_query(a_title.as_str(), cx));
    assert!(rail.read_with(cx, |r, _| {
        r.cards()
            .iter()
            .any(|c| c.relation.as_ref().is_some_and(|x| x.name == "RL 追捕"))
    }));
    rail.update(cx, |r, cx| r.set_filter_query("", cx));

    // Swapping the sole directed row swaps left <-> right without deleting the relation type.
    rail.update(cx, |r, cx| r.swap_row(&RowKey::Stored(row), cx));
    settle(&rail, cx);
    let swapped = relation(&e, "RL 追捕").expect("relation type stays alive after sole-row swap");
    assert_eq!(swapped["rows"].as_array().unwrap().len(), 1);
    assert_eq!(swapped["rows"][0]["left"], json!([b]));
    assert_eq!(swapped["rows"][0]["right"], json!([a]));
}

#[gpui::test]
fn fill_mode_renders_interactive_force_directed_graph_alongside_cards(cx: &mut TestAppContext) {
    let e = env();
    let [a, b, c] = [&e.entries[0].0, &e.entries[1].0, &e.entries[2].0];
    pair(&e, a, b, "RL 图谱甲", "directed");
    pair(&e, b, c, "RL 图谱乙", "symmetric");
    let (rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;
    cx.simulate_resize(size(px(980.), px(700.)));
    rail.update(cx, |r, cx| r.set_fill_width(Some(980.0), cx));
    draw(cx);
    assert!(
        cx.debug_bounds("relations-graph-fill").is_some(),
        "Fill mode mounts the force-directed graph panel"
    );
    assert!(
        cx.debug_bounds("relations-graph-viewport").is_some(),
        "Fill mode mounts the interactive graph viewport"
    );
    rail.update(cx, |r, cx| r.set_fill_width(None, cx));
    draw(cx);
    assert!(
        cx.debug_bounds("relations-graph-fill").is_none(),
        "Exiting Fill mode returns to narrow cards rail"
    );
}

/// The bounds a debug selector was last drawn at.
fn shown_at(cx: &mut VisualTestContext, what: &str) -> Option<gpui::Bounds<gpui::Pixels>> {
    cx.debug_bounds(Box::leak(what.to_owned().into_boxed_str()))
}

/// 2026-12-06 author: the ＋ that adds a name to a side opened a new line
/// under a row when the pointer came onto it, and everything below moved.
/// It now stays on the row's first line (over the end of a name that
/// fills the side) and each × takes its name's mark's place; they fade in
/// and out, nothing moves, and a click on either reaches it alone.
#[gpui::test]
fn a_rows_hover_controls_stay_on_its_line_and_nothing_moves(cx: &mut TestAppContext) {
    let e = env();
    let ids: Vec<String> = e.entries.iter().take(4).map(|(id, _)| id.clone()).collect();
    // Names wider than their side: each fills its side's whole line, so a
    // ＋ after it has no room left there.
    for (entry, title) in ids.iter().zip([
        "Lady Catherine de Bourgh of Rosings Park",
        "格雷斯丘奇街上加德纳先生的那一幢房子",
        "Colonel Fitzwilliam of the regulars, her nephew",
        "朗伯恩村子里班纳特先生的那一间书房",
    ]) {
        call(
            &e.ws,
            "entry.update",
            json!({"book": e.book, "id": entry, "title": title}),
        );
    }
    let first = pair(&e, &ids[0], &ids[1], "RL 悬停", "directed")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let second = pair(&e, &ids[2], &ids[3], "RL 悬停", "directed")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    use gpui::{Modifiers, MouseButton};
    let (rail, mut cx, opened) = open(cx, &e);
    let cx = &mut cx;
    draw(cx);
    let top = |cx: &mut VisualTestContext, row: &str| {
        shown_at(cx, &format!("relations-row-{row}")).expect("the row is drawn")
    };
    // The upper row is hovered; the lower one must not move.
    let (upper, lower, l, r) = if top(cx, &first).top() < top(cx, &second).top() {
        (first, second, &ids[0], &ids[1])
    } else {
        (second, first, &ids[2], &ids[3])
    };
    let row_sel = format!("relations-row-{upper}");
    let below_sel = format!("relations-row-{lower}");
    let plus_left = format!("relations-row-{upper}-add-left");
    let plus_right = format!("relations-row-{upper}-add-right");
    let row_before = shown_at(cx, &row_sel).unwrap();
    let below_before = shown_at(cx, &below_sel).unwrap();
    assert!(below_before.top() >= row_before.bottom());
    assert!(
        shown_at(cx, &plus_left).is_none(),
        "no ＋ before the pointer comes"
    );

    rail.update(cx, |rail, cx| {
        rail.set_hover(Some(RowKey::Stored(upper.clone())), cx)
    });
    // While it fades in, nothing has moved.
    wait_for(cx, "the ＋ to start fading in", |cx| {
        shown_at(cx, &plus_left).is_some()
    });
    assert_eq!(shown_at(cx, &row_sel).unwrap(), row_before);
    wait_for(cx, "the ＋ to fade in", |cx| {
        rail.read_with(cx, |rail, _| {
            rail.row_controls_level(&RowKey::Stored(upper.clone()), false) == (1.0, false)
        })
    });
    assert_eq!(
        shown_at(cx, &row_sel).unwrap(),
        row_before,
        "the row keeps its size"
    );
    assert_eq!(
        shown_at(cx, &below_sel).unwrap(),
        below_before,
        "nothing below moves"
    );
    let arrow = shown_at(cx, &format!("relations-row-{upper}-arrow")).unwrap();
    for (plus, side, chip) in [(&plus_left, "left", l), (&plus_right, "right", r)] {
        let plus = shown_at(cx, plus).unwrap();
        let side = shown_at(cx, &format!("relations-row-{upper}-{side}")).unwrap();
        let chip = shown_at(cx, &format!("relations-row-{upper}-{chip}-chip")).unwrap();
        assert!(
            plus.top() >= chip.top() && plus.bottom() <= chip.bottom(),
            "the ＋ is on the name's line: {plus:?} {chip:?}"
        );
        assert!(
            plus.right() <= side.right() && plus.left() >= side.left(),
            "the ＋ ends its own side: {plus:?} {side:?}"
        );
        assert!(
            plus.left() < chip.right(),
            "with no room it lies over the name: {plus:?} {chip:?}"
        );
    }
    assert!(shown_at(cx, &plus_left).unwrap().right() <= arrow.left());
    let remove_sel = format!("relations-row-{upper}-{l}-remove");
    let remove = shown_at(cx, &remove_sel).unwrap();
    let chip = shown_at(cx, &format!("relations-row-{upper}-{l}-chip")).unwrap();
    assert!(
        remove.left() >= chip.left()
            && remove.left() <= chip.left() + px(2.0)
            && remove.right() <= chip.right()
            && remove.top() >= chip.top()
            && remove.bottom() <= chip.bottom(),
        "the × takes its name's mark's place, taking no room: {remove:?} {chip:?}"
    );
    let plus = shown_at(cx, &plus_left).unwrap();
    // Not even under the ＋'s 12 px wash.
    assert!(
        remove.right() <= plus.left() - px(12.0),
        "the side's ＋ never covers a name's ×: {remove:?} {plus:?}"
    );
    rail.update(cx, |rail, cx| rail.set_hover(None, cx));
    wait_for(cx, "the ＋ to fade out", |cx| {
        shown_at(cx, &plus_left).is_none()
    });
    assert_eq!(shown_at(cx, &row_sel).unwrap(), row_before);
    assert_eq!(shown_at(cx, &below_sel).unwrap(), below_before);

    // The ＋ lies over the end of a name and the × over its mark: a click
    // on either does its own thing only, and the name under it stays shut.
    let left_of = |e: &Env| -> Vec<String> {
        relation(e, "RL 悬停").unwrap()["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == upper.as_str())
            .map(|row| serde_json::from_value(row["left"].clone()).unwrap())
            .unwrap_or_default()
    };
    // The pointer itself on the row: its card (one with no description
    // yet) shows its own buttons as well, and still nothing moves.
    let on_name = shown_at(cx, &format!("relations-row-{upper}-{l}-chip"))
        .unwrap()
        .center();
    cx.simulate_mouse_move(on_name, None::<MouseButton>, Modifiers::default());
    wait_for(cx, "the pointer to bring the ＋ back", |cx| {
        rail.read_with(cx, |rail, _| {
            rail.row_controls_level(&RowKey::Stored(upper.clone()), false) == (1.0, false)
        })
    });
    assert_eq!(
        shown_at(cx, &row_sel).unwrap(),
        row_before,
        "the pointer on the row moves nothing"
    );
    assert_eq!(shown_at(cx, &below_sel).unwrap(), below_before);
    let at = shown_at(cx, &plus_left).unwrap().center();
    cx.simulate_mouse_move(at, None::<MouseButton>, Modifiers::default());
    draw(cx);
    cx.simulate_click(at, Modifiers::default());
    draw(cx);
    let picking = rail.read_with(cx, |rail, _| {
        rail.picking().map(|(row, side)| (row.clone(), side))
    });
    assert_eq!(
        picking,
        Some((RowKey::Stored(upper.clone()), RelationSide::Left)),
        "the ＋ opens its list (clicked at {at:?})"
    );
    assert!(
        opened.borrow().is_empty(),
        "the name under the ＋ stays shut"
    );
    rail.update(cx, |rail, cx| rail.close_picker(cx));
    draw(cx);
    assert_eq!(left_of(&e), std::slice::from_ref(l));
    let at = shown_at(cx, &remove_sel).unwrap().center();
    cx.simulate_mouse_move(at, None::<MouseButton>, Modifiers::default());
    draw(cx);
    cx.simulate_click(at, Modifiers::default());
    settle(&rail, cx);
    wait_for(cx, "the × to take the name off its side", |_| {
        left_of(&e).is_empty()
    });
    assert!(
        opened.borrow().is_empty(),
        "the name under the × stays shut"
    );
}

/// The head's ＋ with a column of cards already there: the new card goes
/// on top and is shown, the caret in its name. (Found in r1206's
/// real-window pass: the list kept the old top card in place, so the new
/// card sat above the view and what the author typed went nowhere.)
#[gpui::test]
fn a_new_card_shows_on_top_of_a_full_column(cx: &mut TestAppContext) {
    let e = env();
    let ids: Vec<&String> = e.entries.iter().map(|(id, _)| id).collect();
    let n = ids.len();
    for k in 0..14 {
        pair(
            &e,
            ids[k % n],
            ids[(k + 1) % n],
            &format!("RL 早先 {k}"),
            "directed",
        );
    }
    use gpui::{ScrollDelta, ScrollEvent, point};
    let (rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;
    draw(cx);
    let draft_row = |rail: &Entity<RelationsRail>, cx: &mut VisualTestContext| {
        let key = rail.read_with(cx, |r, _| r.drafts()[0].key);
        shown_at(cx, &format!("relations-row-draft-{key}"))
    };
    // At the top of the column: the new card comes in on top, in view,
    // before and after it is named.
    cx.update(|window, cx| rail.update(cx, |r, cx| r.new_card(window, cx)));
    draw(cx);
    assert!(draft_row(&rail, cx).is_some(), "the new card is in view");
    cx.simulate_input("RL 新卡");
    cx.simulate_keystrokes("enter");
    settle(&rail, cx);
    assert!(
        relation(&e, "RL 新卡").is_some(),
        "the name typed went into the new card"
    );
    draw(cx);
    assert!(
        draft_row(&rail, cx).is_some(),
        "named, the card stays in view, its empty row ready"
    );
    // Scrolled down the column: the ＋ goes back to the top.
    rail.update(cx, |r, cx| {
        let key = RowKey::Draft(r.drafts()[0].key);
        r.delete_row(&key, cx)
    });
    settle(&rail, cx);
    draw(cx);
    let first_row = rail.read_with(cx, |r, _| r.cards()[0].rows[0].id.clone());
    let first_row = format!("relations-row-{first_row}");
    assert!(shown_at(cx, &first_row).is_some());
    let at = point(px(180.0), px(450.0));
    cx.simulate_mouse_move(at, None::<gpui::MouseButton>, gpui::Modifiers::default());
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.0), px(-600.0))),
        ..Default::default()
    });
    draw(cx);
    assert!(
        shown_at(cx, &first_row).is_none(),
        "scrolled, the top card is out of view"
    );
    cx.update(|window, cx| rail.update(cx, |r, cx| r.new_card(window, cx)));
    draw(cx);
    assert!(
        draft_row(&rail, cx).is_some(),
        "the new card is brought into view"
    );
    cx.simulate_input("RL 又一张");
    cx.simulate_keystrokes("enter");
    settle(&rail, cx);
    assert!(relation(&e, "RL 又一张").is_some());
}

/// 2026-12-06 author: 「reverse一条关系不要改变它的位置」. A one-way row
/// turned round stays where it was among its card's rows and keeps its
/// id; one undo turns it back.
#[gpui::test]
fn reversing_a_row_keeps_its_place(cx: &mut TestAppContext) {
    let e = env();
    let ids: Vec<String> = e.entries.iter().take(6).map(|(id, _)| id.clone()).collect();
    for (l, r) in [(0, 1), (2, 3), (4, 5)] {
        pair(&e, &ids[l], &ids[r], "RL 掉头", "directed");
    }
    let rows = |e: &Env| -> Vec<Value> {
        relation(e, "RL 掉头").unwrap()["rows"]
            .as_array()
            .unwrap()
            .clone()
    };
    let order = |e: &Env| -> Vec<String> {
        rows(e)
            .iter()
            .map(|r| r["id"].as_str().unwrap().to_owned())
            .collect()
    };
    let before = order(&e);
    assert_eq!(before.len(), 3);
    let middle = rows(&e)[1].clone();
    let (rail, mut cx, _) = open(cx, &e);
    let cx = &mut cx;
    rail.update(cx, |rail, cx| {
        rail.swap_row(&RowKey::Stored(before[1].clone()), cx)
    });
    settle(&rail, cx);
    wait_for(cx, "the row to be reversed", |_| {
        rows(&e).iter().any(|row| row["left"] == middle["right"])
    });
    let turned_left: Vec<String> = serde_json::from_value(middle["right"].clone()).unwrap();
    wait_for(cx, "the rail to show it", |cx| {
        rail.read_with(cx, |rail, _| {
            rail_relation(rail, "RL 掉头")
                .is_some_and(|r| r.rows.iter().any(|row| row.left == turned_left))
        })
    });
    assert_eq!(order(&e), before, "the reversed row stays second");
    let turned = rows(&e)[1].clone();
    assert_eq!(turned["left"], middle["right"]);
    assert_eq!(turned["right"], middle["left"]);
    let shown: Vec<String> = rail.read_with(cx, |rail, _| {
        rail.cards()
            .iter()
            .find(|c| c.relation.as_ref().is_some_and(|x| x.name == "RL 掉头"))
            .unwrap()
            .rows
            .iter()
            .map(|row| row.id.clone())
            .collect()
    });
    assert_eq!(shown, before, "the rail shows it in the same place");
    // One undo step turns it back, in the same place.
    e.ws.undo_in(&Actor::User, &e.book, None).unwrap().unwrap();
    assert_eq!(order(&e), before);
    let back = rows(&e)[1].clone();
    assert_eq!(back["left"], middle["left"]);
    assert_eq!(back["right"], middle["right"]);
}

/// The rail filling a 980 × 700 window: the graph beside the cards.
fn open_filled(
    cx: &mut TestAppContext,
    e: &Env,
) -> (
    Entity<RelationsRail>,
    VisualTestContext,
    Rc<std::cell::RefCell<Vec<String>>>,
) {
    open_filled_at(cx, e, 980.0)
}

/// [`open_filled`] in a window (and a fill) `width` wide.
fn open_filled_at(
    cx: &mut TestAppContext,
    e: &Env,
    width: f32,
) -> (
    Entity<RelationsRail>,
    VisualTestContext,
    Rc<std::cell::RefCell<Vec<String>>>,
) {
    let (rail, mut vcx, opened) = open(cx, e);
    vcx.simulate_resize(size(px(width), px(700.)));
    rail.update(&mut vcx, |r, cx| r.set_fill_width(Some(width), cx));
    draw(&mut vcx);
    draw(&mut vcx);
    (rail, vcx, opened)
}

/// Draws frame after frame until the graph has come to rest.
fn until_still(rail: &Entity<RelationsRail>, cx: &mut VisualTestContext) -> usize {
    let graph = rail.read_with(cx, |r, _| r.graph().clone());
    let mut frames = 0;
    while graph.read_with(cx, |g, _| g.is_running()) {
        draw(cx);
        frames += 1;
        assert!(frames < 1500, "the graph never came to rest");
    }
    frames
}

/// 2026-12-06 author: 「右栏铺满时滚动操作和左栏island之类的不一样，是默认zoom。
/// 需要对齐左栏默认滚动和cmd才是zoom」. Scrolling pans; ⌘ or Ctrl with the
/// wheel, or a pinch, zooms about the pointer, in the islands' steps.
#[gpui::test]
fn the_filled_graph_pans_on_scroll_and_zooms_with_command_or_a_pinch(cx: &mut TestAppContext) {
    use gpui::{Modifiers, PinchEvent, ScrollDelta, ScrollEvent, point};
    let e = env();
    let [a, b] = [&e.entries[0].0, &e.entries[1].0];
    pair(&e, a, b, "RL 滚动", "directed");
    let (rail, mut cx, _) = open_filled(cx, &e);
    let cx = &mut cx;
    let graph = rail.read_with(cx, |r, _| r.graph().clone());
    let vp = cx.debug_bounds("relations-graph-viewport").unwrap();
    // A point off the middle: a zoom keeps the world point under it.
    let at = vp.center() + point(px(60.0), px(-40.0));
    cx.simulate_mouse_move(at, None::<gpui::MouseButton>, Modifiers::default());
    // Two names fit at 100 %; the view follows them until the scroll.
    let (pan0, zoom0) = graph.read_with(cx, |g, _| (g.pan(), g.zoom()));
    assert_eq!(zoom0, 1.0);
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(25.0), px(15.0))),
        ..Default::default()
    });
    draw(cx);
    assert_eq!(
        graph.read_with(cx, |g, _| (g.pan(), g.zoom())),
        ((pan0.0 + 25.0, pan0.1 + 15.0), 1.0),
        "a plain scroll pans"
    );
    let world = |cx: &mut VisualTestContext| {
        graph.read_with(cx, |g, _| {
            let (pan, zoom) = (g.pan(), g.zoom());
            (
                (f32::from(at.x - vp.center().x) - pan.0) / zoom,
                (f32::from(at.y - vp.center().y) - pan.1) / zoom,
            )
        })
    };
    let under = world(cx);
    let close = |p: (f32, f32), q: (f32, f32)| (p.0 - q.0).abs() < 0.01 && (p.1 - q.1).abs() < 0.01;
    // ⌘ and the wheel zoom in about the pointer.
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.0), px(-50.0))),
        modifiers: Modifiers {
            platform: true,
            ..Default::default()
        },
        ..Default::default()
    });
    draw(cx);
    let zoom = graph.read_with(cx, |g, _| g.zoom());
    assert!((zoom - 1.15).abs() < 1e-4, "{zoom}");
    assert!(close(world(cx), under), "{:?} {under:?}", world(cx));
    // Ctrl (Windows, Linux) zooms too, out this time.
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.0), px(50.0))),
        modifiers: Modifiers {
            control: true,
            ..Default::default()
        },
        ..Default::default()
    });
    draw(cx);
    let zoom = graph.read_with(cx, |g, _| g.zoom());
    assert!((zoom - 1.15 * 0.85).abs() < 1e-4, "{zoom}");
    assert!(close(world(cx), under));
    // A pinch zooms as well.
    cx.simulate_event(PinchEvent {
        position: at,
        delta: 0.2,
        ..Default::default()
    });
    draw(cx);
    let pinched = graph.read_with(cx, |g, _| g.zoom());
    assert!((pinched - zoom * 1.2).abs() < 1e-4, "{pinched}");
    assert!(close(world(cx), under));
}

/// 2026-12-06 (real window): a scroll that carried a hovered name away
/// from a still pointer left it lit and the rest of the graph dimmed. The
/// scroll itself moves the hover to what the pointer is over now, so the
/// one frame it asks for draws it (a hover found only while drawing stays
/// unpainted: nothing asks for another frame).
#[gpui::test]
fn a_scroll_under_a_still_pointer_moves_the_hover_with_the_graph(cx: &mut TestAppContext) {
    use gpui::{Modifiers, MouseButton, ScrollDelta, ScrollEvent, point};
    let e = env();
    let [a, b] = [&e.entries[0].0, &e.entries[1].0];
    pair(&e, a, b, "RL 滚走", "directed");
    let (rail, mut cx, _) = open_filled(cx, &e);
    let cx = &mut cx;
    let graph = rail.read_with(cx, |r, _| r.graph().clone());
    until_still(&rail, cx);
    let at = graph.read_with(cx, |g, _| g.node_bounds(a).unwrap().center());
    cx.simulate_mouse_move(at, None::<MouseButton>, Modifiers::default());
    draw(cx);
    assert_eq!(
        graph.read_with(cx, |g, _| g.hovered().map(str::to_owned)),
        Some(a.clone())
    );
    let scroll = |cx: &mut VisualTestContext, dy: f32| {
        cx.simulate_event(ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.0), px(dy))),
            ..Default::default()
        });
        cx.run_until_parked();
        graph.read_with(cx, |g, _| g.hovered().map(str::to_owned))
    };
    assert_eq!(
        scroll(cx, 300.0),
        None,
        "the name went away from the pointer; nothing stays lit"
    );
    draw(cx);
    assert!(
        !graph
            .read_with(cx, |g, _| g.node_bounds(a).unwrap())
            .contains(&at),
        "the name was carried away"
    );
    assert_eq!(
        scroll(cx, -300.0),
        Some(a.clone()),
        "scrolled back under the pointer, it is lit again"
    );
    draw(cx);
    assert!(
        graph
            .read_with(cx, |g, _| g.node_bounds(a).unwrap())
            .contains(&at)
    );
}

/// 2026-12-06 (the supervisor's real-window pass): opened, the graph's
/// outlying pairs settled half out of the panel. The view now keeps every
/// name in sight while the graph spreads and at rest, zooming out (never
/// in past 100 %) as it needs, until the author scrolls, zooms or presses;
/// the zoom reset hands the view back to it.
#[gpui::test]
fn the_filled_graph_keeps_every_name_in_view_until_the_author_moves_it(cx: &mut TestAppContext) {
    use gpui::{Modifiers, ScrollDelta, ScrollEvent, point};
    let e = env();
    let ids: Vec<&String> = e.entries.iter().map(|(id, _)| id).take(24).collect();
    assert!(ids.len() >= 12, "the tiny seed has names enough");
    // A hub with spokes, and loose pairs that drift to the edges.
    for (k, id) in ids.iter().enumerate().skip(1) {
        if k % 4 == 0 && k + 1 < ids.len() {
            pair(&e, id, ids[k + 1], "RL 视野乙", "directed");
        } else if k % 4 != 1 || k == 1 {
            pair(&e, ids[0], id, "RL 视野甲", "directed");
        }
    }
    let (rail, mut vcx, _) = open(cx, &e);
    let cx = &mut vcx;
    // A small window: the graph's panel is about 380 × 330.
    cx.simulate_resize(size(px(700.), px(420.)));
    rail.update(cx, |r, cx| r.set_fill_width(Some(700.0), cx));
    draw(cx);
    let graph = rail.read_with(cx, |r, _| r.graph().clone());
    let all_in_view = |cx: &mut VisualTestContext| {
        let vp = cx.debug_bounds("relations-graph-viewport").unwrap();
        graph.read_with(cx, |g, _| {
            g.simulation().nodes().iter().all(|n| {
                g.node_bounds(&n.id).is_some_and(|b| {
                    b.left() >= vp.left()
                        && b.right() <= vp.right()
                        && b.top() >= vp.top()
                        && b.bottom() <= vp.bottom()
                })
            })
        })
    };
    // While it spreads, and at rest.
    for _ in 0..40 {
        draw(cx);
        assert!(all_in_view(cx), "every name in view while it spreads");
    }
    until_still(&rail, cx);
    draw(cx);
    assert!(all_in_view(cx), "every name in view at rest");
    let zoom = graph.read_with(cx, |g, _| g.zoom());
    assert!(zoom < 1.0, "it zoomed out to fit: {zoom}");

    // A scroll makes the view the author's: it stays where it was put.
    let vp = cx.debug_bounds("relations-graph-viewport").unwrap();
    let pan0 = graph.read_with(cx, |g, _| g.pan());
    cx.simulate_event(ScrollEvent {
        position: vp.center(),
        delta: ScrollDelta::Pixels(point(px(0.0), px(400.0))),
        modifiers: Modifiers::default(),
        ..Default::default()
    });
    for _ in 0..3 {
        draw(cx);
    }
    assert_eq!(
        graph.read_with(cx, |g, _| g.pan()),
        (pan0.0, pan0.1 + 400.0)
    );
    assert!(!graph.read_with(cx, |g, _| g.follows()));
    assert!(!all_in_view(cx), "scrolled 400 down, names leave the panel");

    // The zoom reset gives it back to the whole graph.
    graph.update(cx, |g, cx| g.fit_view(cx));
    draw(cx);
    assert!(all_in_view(cx), "the reset brings every name back");
    assert_eq!(graph.read_with(cx, |g, _| g.pan()), pan0);
}

/// 2026-12-06 author: 「所有node堆在一起无法拖动」. Opened, the names spread
/// out from the middle and slow to a stop, after which frames move
/// nothing; a name pressed and moved follows the pointer and pulls its
/// neighbours, and let go it is free again; the paper pressed and moved
/// pans; a press that does not move is a click, which opens the name's
/// detail card (r1206 R2b; it opened the entry until then).
#[gpui::test]
fn the_filled_graph_settles_and_its_names_can_be_dragged(cx: &mut TestAppContext) {
    use gpui::{Modifiers, MouseButton, point};
    let e = env();
    let [a, b, c] = [&e.entries[0].0, &e.entries[1].0, &e.entries[2].0];
    pair(&e, a, b, "RL 拖动", "directed");
    pair(&e, b, c, "RL 拖动", "directed");
    let (rail, mut cx, opened) = open_filled(cx, &e);
    let cx = &mut cx;
    let graph = rail.read_with(cx, |r, _| r.graph().clone());
    assert!(
        graph.read_with(cx, |g, _| g.is_running()),
        "it starts moving"
    );
    let frames = until_still(&rail, cx);
    assert!(frames > 100, "it moved for a while: {frames}");
    // At rest frames take no steps.
    let steps = graph.read_with(cx, |g, _| g.simulation().steps());
    for _ in 0..5 {
        draw(cx);
    }
    assert_eq!(graph.read_with(cx, |g, _| g.simulation().steps()), steps);
    let boxes: Vec<_> = [a, b, c]
        .iter()
        .map(|id| graph.read_with(cx, |g, _| g.node_bounds(id).unwrap()))
        .collect();
    for i in 0..3 {
        for j in (i + 1)..3 {
            assert!(
                !boxes[i].intersects(&boxes[j]),
                "no two names overlap at rest: {boxes:?}"
            );
        }
    }
    // Each name's accessible element sits on its box.
    let el = shown_at(cx, &format!("relations-graph-node-{b}")).unwrap();
    assert!(
        (el.origin.x - boxes[1].origin.x).abs() < px(1.0)
            && (el.origin.y - boxes[1].origin.y).abs() < px(1.0),
        "{el:?} {:?}",
        boxes[1]
    );

    // Drag b 120 right and 40 down, a step at a time.
    let pos = |cx: &mut VisualTestContext, id: &str| {
        graph.read_with(cx, |g, _| g.simulation().position(id).unwrap())
    };
    let (a0, c0) = (pos(cx, a), pos(cx, c));
    let from = boxes[1].center();
    cx.simulate_mouse_move(from, None::<MouseButton>, Modifiers::default());
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    for k in 1..=30 {
        let to = from + point(px(4.0 * k as f32), px(4.0 * k as f32 / 3.0));
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        draw(cx);
        let center = graph.read_with(cx, |g, _| g.node_bounds(b).unwrap().center());
        assert!(
            (center.x - to.x).abs() < px(0.6) && (center.y - to.y).abs() < px(0.6),
            "the held name stays under the pointer: {center:?} {to:?}"
        );
    }
    assert_eq!(
        graph.read_with(cx, |g, _| g.simulation().held().map(str::to_owned)),
        Some(b.clone())
    );
    assert!(
        pos(cx, a).0 > a0.0 && pos(cx, c).0 > c0.0,
        "its neighbours came along"
    );
    let to = from + point(px(120.0), px(40.0));
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    draw(cx);
    assert!(
        graph.read_with(cx, |g, _| g.simulation().held().is_none()),
        "let go, it is free"
    );
    assert!(opened.borrow().is_empty(), "a drag is not a click");
    until_still(&rail, cx);
    assert!(graph.read_with(cx, |g, _| g.simulation().node(b).unwrap().fixed.is_none()));

    // The paper: a drag pans; the names stay where they are in the world.
    let vp = cx.debug_bounds("relations-graph-viewport").unwrap();
    let blank = point(vp.left() + px(6.0), vp.bottom() - px(6.0));
    assert!(graph.read_with(cx, |g, _| {
        g.simulation()
            .nodes()
            .iter()
            .all(|n| g.node_bounds(&n.id).is_none_or(|b| !b.contains(&blank)))
    }));
    let (pan0, b1) = (graph.read_with(cx, |g, _| g.pan()), pos(cx, b));
    cx.simulate_mouse_move(blank, None::<MouseButton>, Modifiers::default());
    cx.simulate_mouse_down(blank, MouseButton::Left, Modifiers::default());
    let moved = blank + point(px(50.0), px(-20.0));
    cx.simulate_mouse_move(moved, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(moved, MouseButton::Left, Modifiers::default());
    draw(cx);
    let pan1 = graph.read_with(cx, |g, _| g.pan());
    assert_eq!((pan1.0 - pan0.0, pan1.1 - pan0.1), (50.0, -20.0));
    assert_eq!(pos(cx, b), b1);
    assert!(
        !graph.read_with(cx, |g, _| g.is_running()),
        "panning does not stir the names"
    );

    // A press that does not move is a click: the detail card opens on the
    // name (`a_name_in_the_filled_graph_opens_the_shared_detail_card`).
    let at = graph.read_with(cx, |g, _| g.node_bounds(c).unwrap().center());
    cx.simulate_mouse_move(at, None::<MouseButton>, Modifiers::default());
    cx.simulate_click(at, Modifiers::default());
    draw(cx);
    assert!(opened.borrow().is_empty());
    assert_eq!(rail.read_with(cx, |r, cx| r.peeked(cx)), Some(c.clone()));
}

/// 2026-12-06 author (r1206, the fifth point): 「右栏关系铺满时，点图上的名字，
/// 右侧弹出同一张详情卡、能按「编辑」展开成 sheet 快速编辑，和左栏白板、群岛
/// 一致」. A click on a name opens the shared detail card over the graph's top
/// right and draws the name selected; the same click closes it, another name
/// moves it, blank paper leaves it. The wheel (⌘ or not), the pointer and a
/// click over the card stay with it. 「编辑」 grows it into the sheet; Esc
/// takes away the sheet, then the card. A double click opens the entry in a
/// tab, as on the board; a drag is no click, and a held name follows the
/// pointer under the card too. The sheet's own header keeps its buttons
/// inside the sheet at this width.
#[gpui::test]
fn a_name_in_the_filled_graph_opens_the_shared_detail_card(cx: &mut TestAppContext) {
    use gpui::{
        Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, ScrollDelta, ScrollEvent, point,
    };
    let e = env();
    let [a, b, c] = [&e.entries[0].0, &e.entries[1].0, &e.entries[2].0];
    pair(&e, a, b, "RL 详情", "directed");
    pair(&e, b, c, "RL 详情", "directed");
    // Wide enough for the sheet's floor beside at least as much graph.
    let (rail, mut cx, opened) = open_filled_at(cx, &e, 1500.0);
    let cx = &mut cx;
    let graph = rail.read_with(cx, |r, _| r.graph().clone());
    until_still(&rail, cx);
    let shows = |cx: &mut VisualTestContext, what: &'static str| cx.debug_bounds(what).is_some();
    let peeked = |cx: &mut VisualTestContext| rail.read_with(cx, |r, cx| r.peeked(cx));
    let center = |cx: &mut VisualTestContext, id: &str| {
        graph.read_with(cx, |g, _| g.node_bounds(id).unwrap().center())
    };
    let click = |cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>| {
        cx.simulate_mouse_move(at, None::<MouseButton>, Modifiers::default());
        cx.simulate_click(at, Modifiers::default());
        draw(cx);
    };
    let vp = cx.debug_bounds("relations-graph-viewport").unwrap();
    let blank = point(vp.left() + px(6.0), vp.bottom() - px(6.0));
    let pan_clear = |cx: &mut VisualTestContext, id: &str| {
        let sheet_left = cx
            .debug_bounds("peek-sheet")
            .map_or(vp.right() - px(dr_view_peek::SHEET_MIN_WIDTH), |s| s.left());
        let at = center(cx, id);
        if at.x >= sheet_left - px(16.0) || at.x <= vp.left() + px(16.0) {
            let dx = (vp.left() + px(64.0)) - at.x;
            cx.simulate_event(ScrollEvent {
                position: blank,
                delta: ScrollDelta::Pixels(point(dx, px(0.0))),
                ..Default::default()
            });
            draw(cx);
        }
        center(cx, id)
    };
    assert!(graph.read_with(cx, |g, _| {
        g.simulation()
            .nodes()
            .iter()
            .all(|n| g.node_bounds(&n.id).is_none_or(|b| !b.contains(&blank)))
    }));

    // One click: opens the temporary editor sheet directly at the graph's right,
    // nothing opened in a tab.
    let at = center(cx, a);
    click(cx, at);
    wait_for(cx, "the sheet", |cx| shows(cx, "peek-sheet"));
    assert_eq!(peeked(cx), Some(a.clone()));
    assert!(!shows(cx, "peek-card"), "direct-to-sheet skips small card");
    assert!(opened.borrow().is_empty(), "a click opens no tab");
    let sheet = cx.debug_bounds("peek-sheet").unwrap();
    assert!(
        vp.contains(&sheet.origin) && sheet.right() <= vp.right() && sheet.left() >= vp.left(),
        "over the graph's right: {sheet:?} in {vp:?}"
    );
    // The name is drawn selected with the pointer off it.
    cx.simulate_mouse_move(blank, None::<MouseButton>, Modifiers::default());
    draw(cx);
    assert_eq!(
        graph.read_with(cx, |g, _| g.hovered().map(str::to_owned)),
        None
    );
    assert_eq!(
        graph.read_with(cx, |g, _| g.lit_names().to_vec()),
        vec![a.clone()],
        "the peeked name is drawn selected"
    );
    // The same name closes it; a click opens it again; another name moves it.
    let at = pan_clear(cx, a);
    click(cx, at);
    assert_eq!(peeked(cx), None);
    assert!(!shows(cx, "peek-sheet"));
    let at = center(cx, a);
    click(cx, at);
    assert_eq!(peeked(cx), Some(a.clone()));
    let at = pan_clear(cx, b);
    click(cx, at);
    assert_eq!(peeked(cx), Some(b.clone()));
    cx.simulate_mouse_move(blank, None::<MouseButton>, Modifiers::default());
    draw(cx);
    assert_eq!(
        graph.read_with(cx, |g, _| g.lit_names().to_vec()),
        vec![b.clone()]
    );
    // Blank paper leaves it open.
    click(cx, blank);
    assert_eq!(peeked(cx), Some(b.clone()), "blank paper leaves the sheet");

    // The sheet keeps the pointer: no hover, no pan or zoom, no click through.
    let sheet = cx.debug_bounds("peek-sheet").unwrap();
    let inside = sheet.center();
    let view = |cx: &mut VisualTestContext| graph.read_with(cx, |g, _| (g.pan(), g.zoom()));
    let before = view(cx);
    cx.simulate_mouse_move(inside, None::<MouseButton>, Modifiers::default());
    draw(cx);
    assert_eq!(
        graph.read_with(cx, |g, _| g.hovered().map(str::to_owned)),
        None
    );
    for modifiers in [
        Modifiers::default(),
        Modifiers {
            platform: true,
            ..Default::default()
        },
    ] {
        cx.simulate_event(ScrollEvent {
            position: inside,
            delta: ScrollDelta::Pixels(point(px(0.0), px(-120.0))),
            modifiers,
            ..Default::default()
        });
        draw(cx);
        assert_eq!(
            view(cx),
            before,
            "the wheel over the sheet leaves the graph"
        );
    }
    click(cx, inside);
    assert_eq!(
        peeked(cx),
        Some(b.clone()),
        "a click on the sheet stays on it"
    );
    assert!(opened.borrow().is_empty());

    // Its header's buttons all stay inside it.
    let sheet = cx.debug_bounds("peek-sheet").unwrap();
    for button in ["se-sheet-open-tab", "se-sheet-close"] {
        let at = cx
            .debug_bounds(button)
            .unwrap_or_else(|| panic!("{button}"));
        assert!(
            at.right() <= sheet.right() && at.left() >= sheet.left(),
            "{button} stays inside the sheet: {at:?} in {sheet:?}"
        );
    }
    // Nor is the sheet ever narrower than `SHEET_MIN_WIDTH`: at its default
    // share of this graph it would be, and the page in it would wrap the
    // summary every few words (2026-12-06, the real window).
    let ratio = rail.read_with(cx, |r, cx| r.peek().unwrap().read(cx).width_ratio());
    let floor = px(dr_view_peek::SHEET_MIN_WIDTH);
    assert!(
        vp.size.width * ratio < floor,
        "the share alone would be narrower: {vp:?} × {ratio}"
    );
    assert!(
        sheet.size.width >= floor && sheet.right() <= vp.right(),
        "the sheet keeps its floor, inside the graph's right edge: {sheet:?} in {vp:?}"
    );
    let beside = cx.debug_bounds("relations-graph-viewport").unwrap();
    assert!(
        beside.right() <= sheet.left() + px(1.0)
            && beside.size.width >= px(dr_ui::components::CANVAS_MIN_WIDTH) - px(1.0),
        "and stands beside the graph, which keeps its own least: {beside:?} {sheet:?}"
    );
    assert!(rail.update(cx, |r, cx| r.dismiss_peek(cx)));
    draw(cx);
    assert!(!shows(cx, "peek-sheet"));
    assert_eq!(peeked(cx), None);
    assert!(
        !rail.update(cx, |r, cx| r.dismiss_peek(cx)),
        "nothing left for Esc to take: the fill goes next"
    );
    cx.simulate_mouse_move(blank, None::<MouseButton>, Modifiers::default());
    draw(cx);
    assert!(graph.read_with(cx, |g, _| g.lit_names().is_empty()));

    // A double click opens the entry in a tab (its first click opens the sheet).
    let at = pan_clear(cx, c);
    cx.simulate_mouse_move(at, None::<MouseButton>, Modifiers::default());
    for count in [1, 2] {
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count: count,
            first_mouse: false,
        });
        cx.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count: count,
        });
        draw(cx);
    }
    assert_eq!(opened.borrow().as_slice(), std::slice::from_ref(c));
    assert_eq!(peeked(cx), Some(c.clone()));

    // A drag is no click; the held name follows the pointer under the sheet.
    let sheet = cx.debug_bounds("peek-sheet").unwrap();
    let from = pan_clear(cx, a);
    let to = sheet.center();
    cx.simulate_mouse_move(from, None::<MouseButton>, Modifiers::default());
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    for k in 1..=20 {
        let f = k as f32 / 20.0;
        let step = point(from.x + (to.x - from.x) * f, from.y + (to.y - from.y) * f);
        cx.simulate_mouse_move(step, MouseButton::Left, Modifiers::default());
        draw(cx);
    }
    let held = graph.read_with(cx, |g, _| g.node_bounds(a).unwrap().center());
    assert!(
        (held.x - to.x).abs() < px(0.6) && (held.y - to.y).abs() < px(0.6),
        "the held name stays under the pointer over the card: {held:?} {to:?}"
    );
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    draw(cx);
    // A whole drag inside one frame (the debug bridge's, and a quick hand's)
    // carries the name too: nothing is drawn between the press and the
    // release, so a listener put up only while a pressed frame draws would
    // never hear it.
    let far = |p: gpui::Point<gpui::Pixels>, q: gpui::Point<gpui::Pixels>| {
        f32::from(p.x - q.x).hypot(f32::from(p.y - q.y))
    };
    let from = pan_clear(cx, b);
    let onto = sheet.center();
    assert!(far(from, onto) > 120.0, "it starts well away: {from:?}");
    cx.simulate_mouse_move(from, None::<MouseButton>, Modifiers::default());
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    for k in 1..=6 {
        let f = k as f32 / 6.0;
        cx.simulate_mouse_move(
            point(
                from.x + (onto.x - from.x) * f,
                from.y + (onto.y - from.y) * f,
            ),
            MouseButton::Left,
            Modifiers::default(),
        );
    }
    cx.simulate_mouse_up(onto, MouseButton::Left, Modifiers::default());
    draw(cx);
    // Let go, the graph takes a step, so it lands near the drop point, not
    // on it (`a_name_dropped_before_a_step_lands_where_it_was_let_go`).
    let dropped = graph.read_with(cx, |g, _| g.node_bounds(b).unwrap().center());
    assert!(
        far(dropped, onto) < far(dropped, from) && far(dropped, onto) < 80.0,
        "a one-frame drag lands near where it was let go: {dropped:?} {onto:?} from {from:?}"
    );
    assert!(graph.read_with(cx, |g, _| g.simulation().held().is_none()));
    assert_eq!(opened.borrow().as_slice(), std::slice::from_ref(c));
    assert_eq!(
        peeked(cx),
        Some(c.clone()),
        "a drag leaves the card as it was"
    );
}

/// The sheet's floor gives way on a narrow graph (a narrow window with the
/// left column open), which keeps half where a sidebar's
/// width would be more.
#[gpui::test]
fn a_narrow_graph_keeps_half_beside_its_sheet(cx: &mut TestAppContext) {
    use gpui::Modifiers;
    let e = env();
    let [a, b] = [&e.entries[0].0, &e.entries[1].0];
    pair(&e, a, b, "RL 窄", "directed");
    let (rail, mut cx, _) = open_filled_at(cx, &e, 820.0);
    let cx = &mut cx;
    let graph = rail.read_with(cx, |r, _| r.graph().clone());
    until_still(&rail, cx);
    let vp = cx.debug_bounds("relations-graph-viewport").unwrap();
    assert!(
        vp.size.width < px(dr_view_peek::SHEET_MIN_WIDTH) * 2.0,
        "a graph too narrow for the floor: {vp:?}"
    );
    let at = graph.read_with(cx, |g, _| g.node_bounds(a).unwrap().center());
    cx.simulate_mouse_move(at, None::<gpui::MouseButton>, Modifiers::default());
    cx.simulate_click(at, Modifiers::default());
    draw(cx);
    wait_for(cx, "the sheet", |cx| {
        cx.debug_bounds("peek-sheet").is_some()
    });
    let sheet = cx.debug_bounds("peek-sheet").unwrap();
    let beside = cx.debug_bounds("relations-graph-viewport").unwrap();
    let ratio = rail.read_with(cx, |r, cx| r.peek().unwrap().read(cx).width_ratio());
    assert!(
        beside.right() <= sheet.left() + px(1.0)
            && (beside.size.width - vp.size.width * 0.5).abs() < px(1.0),
        "half each: {beside:?} {sheet:?} of {vp:?}"
    );
    assert!(
        sheet.size.width > vp.size.width * ratio,
        "still wider than its share alone: {sheet:?}, {ratio} of {vp:?}"
    );
    let expected = rail.read_with(cx, |r, cx| {
        r.peek()
            .unwrap()
            .read(cx)
            .sheet_width(f32::from(vp.size.width))
    });
    assert!(
        (f32::from(sheet.size.width) - expected).abs() < 0.5,
        "`sheet_width` says what is drawn: {sheet:?} vs {expected}"
    );
}

/// 2026-12-23: the graph gives way to the sheet, and the names stay where
/// they were on screen (its pan is from the middle, which moves), but for a
/// clicked name the sheet would have cut off, which comes out from the edge.
/// Closing it brings the rest back where they were.
#[gpui::test]
fn the_names_stay_put_when_the_sheet_opens_beside_the_graph(cx: &mut TestAppContext) {
    use gpui::{Modifiers, MouseButton, ScrollDelta, ScrollEvent, point};
    let e = env();
    let [a, b] = [&e.entries[0].0, &e.entries[1].0];
    pair(&e, a, b, "RL 原处", "directed");
    let (rail, mut cx, opened) = open_filled(cx, &e);
    let cx = &mut cx;
    let graph = rail.read_with(cx, |r, _| r.graph().clone());
    until_still(&rail, cx);
    let vp = cx.debug_bounds("relations-graph-viewport").unwrap();
    let corner = point(vp.left() + px(6.0), vp.bottom() - px(6.0));
    let name = |cx: &mut VisualTestContext, id: &str| {
        graph.read_with(cx, |g, _| g.node_bounds(id).unwrap())
    };
    let put = |cx: &mut VisualTestContext, id: &str, x: gpui::Pixels| {
        let dx = x - name(cx, id).center().x;
        cx.simulate_event(ScrollEvent {
            position: corner,
            delta: ScrollDelta::Pixels(point(dx, px(0.0))),
            ..Default::default()
        });
        draw(cx);
    };
    let click = |cx: &mut VisualTestContext, id: &str| {
        let at = name(cx, id).center();
        cx.simulate_mouse_move(at, None::<MouseButton>, Modifiers::default());
        cx.simulate_click(at, Modifiers::default());
        draw(cx);
        draw(cx);
    };
    let still = |p: gpui::Bounds<gpui::Pixels>, q: gpui::Bounds<gpui::Pixels>| {
        (p.center().x - q.center().x).abs() < px(0.6)
            && (p.center().y - q.center().y).abs() < px(0.6)
    };
    // On the left, clear of the sheet.
    put(cx, a, vp.left() + px(120.0));
    let before = name(cx, a);
    click(cx, a);
    wait_for(cx, "the sheet", |cx| {
        cx.debug_bounds("peek-sheet").is_some()
    });
    let after = name(cx, a);
    assert!(still(before, after), "{before:?} → {after:?}");
    assert!(rail.update(cx, |r, cx| r.dismiss_peek(cx)));
    draw(cx);
    draw(cx);
    let back = name(cx, a);
    assert!(still(before, back), "{before:?} → {back:?}");
    // On the right, where the sheet comes: out from the edge.
    put(cx, a, vp.right() - px(120.0));
    let far = name(cx, a).center();
    click(cx, a);
    let sheet = cx.debug_bounds("peek-sheet").expect("the sheet");
    let out = name(cx, a);
    assert!(
        out.right() < sheet.left() && out.left() > vp.left(),
        "the clicked name in sight: {out:?} {sheet:?}"
    );
    // The second click of a double click falls where the name was, on the
    // sheet: it still opens the name it began on.
    opened.borrow_mut().clear();
    cx.simulate_event(gpui::MouseDownEvent {
        button: MouseButton::Left,
        position: far,
        modifiers: Modifiers::default(),
        click_count: 2,
        first_mouse: false,
    });
    cx.simulate_event(gpui::MouseUpEvent {
        button: MouseButton::Left,
        position: far,
        modifiers: Modifiers::default(),
        click_count: 2,
    });
    draw(cx);
    assert_eq!(opened.borrow().as_slice(), std::slice::from_ref(a));
    // Closed, the graph is back where it was.
    if rail.read_with(cx, |r, cx| r.peeked(cx)).is_some() {
        assert!(rail.update(cx, |r, cx| r.dismiss_peek(cx)));
    }
    draw(cx);
    draw(cx);
    let back = name(cx, a).center();
    assert!((back.x - far.x).abs() < px(0.6), "{far:?} → {back:?}");
}

/// The fifth point in the real workspace: with 「关系」 filling it, Esc takes
/// away the graph's sheet, then its card, and only then the fill.
#[gpui::test]
fn esc_takes_the_graphs_detail_card_before_the_right_fill(cx: &mut TestAppContext) {
    use dr_shell::workspace::{FillPlace, RightTab};
    use gpui::{Modifiers, MouseButton};
    let e = env();
    let [a, b] = [&e.entries[0].0, &e.entries[1].0];
    pair(&e, a, b, "RL 退层", "directed");
    init(
        cx,
        Services {
            library: Some(e.ws.clone()),
            book: Some(e.book.clone()),
            ..Default::default()
        },
    );
    cx.update(dr_view_relations::init);
    let (shell, cx) = cx.add_window_view(Shell::new);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1400.), px(900.)));
    wait_for(cx, "the book", |cx| {
        shell.read_with(cx, |ws, _| ws.book.id == e.book)
    });
    shell.update_in(cx, |ws, window, cx| {
        if !ws.right.open {
            ws.toggle_right(window, cx);
        }
        ws.right.reveal.set(1.0);
        ws.right.panes.reveal(RightTab::Relations);
        assert!(ws.enter_fill(FillPlace::Right, window, cx));
    });
    let node = format!("relations-graph-node-{a}");
    wait_for(cx, "the graph", |cx| shown_at(cx, &node).is_some());
    let rail = cx
        .update(|_, cx| open_rails(cx))
        .into_iter()
        .next()
        .unwrap();
    until_still(&rail, cx);
    let at = shown_at(cx, &node).unwrap().center();
    cx.simulate_mouse_move(at, None::<MouseButton>, Modifiers::default());
    cx.simulate_click(at, Modifiers::default());
    wait_for(cx, "the sheet", |cx| {
        cx.debug_bounds("peek-sheet").is_some()
    });
    let filled = |cx: &mut VisualTestContext| shell.read_with(cx, |ws, _| ws.filled());
    cx.simulate_keystrokes("escape");
    wait_for(cx, "no sheet", |cx| cx.debug_bounds("peek-sheet").is_none());
    assert_eq!(
        filled(cx),
        Some(FillPlace::Right),
        "the sheet went before the fill"
    );
    cx.simulate_keystrokes("escape");
    wait_for(cx, "the fill gone", |cx| filled(cx).is_none());
}

#[gpui::test]
fn filled_graph_node_hover_keeps_regular_weight_while_selected_uses_medium(
    cx: &mut TestAppContext,
) {
    use dr_ui::fonts::weight;
    use gpui::{Modifiers, MouseButton, point};

    let e = env();
    let [a, b] = [&e.entries[0].0, &e.entries[1].0];
    pair(&e, a, b, "RL 悬停字重", "directed");
    let (rail, mut cx, _) = open_filled(cx, &e);
    let cx = &mut cx;
    let graph = rail.read_with(cx, |r, _| r.graph().clone());
    until_still(&rail, cx);

    let vp = cx.debug_bounds("relations-graph-viewport").unwrap();
    let blank = point(vp.left() + px(6.0), vp.bottom() - px(6.0));
    cx.simulate_mouse_move(blank, None::<MouseButton>, Modifiers::default());
    draw(cx);
    assert_eq!(
        graph.read_with(cx, |g, _| g.node_weight(a)),
        Some(weight::REGULAR),
        "resting node text stays regular"
    );

    let at_a = graph.read_with(cx, |g, _| g.node_bounds(a).unwrap().center());
    cx.simulate_mouse_move(at_a, None::<MouseButton>, Modifiers::default());
    draw(cx);
    assert_eq!(
        graph.read_with(cx, |g, _| g.hovered().map(str::to_owned)),
        Some(a.clone())
    );
    assert!(
        graph.read_with(cx, |g, _| g.lit_names().contains(a)),
        "hovered node remains lit"
    );
    assert_eq!(
        graph.read_with(cx, |g, _| g.node_weight(a)),
        Some(weight::REGULAR),
        "hovered-only node must not become bold/medium"
    );

    cx.simulate_click(at_a, Modifiers::default());
    draw(cx);
    assert_eq!(rail.read_with(cx, |r, cx| r.peeked(cx)), Some(a.clone()));
    assert_eq!(
        graph.read_with(cx, |g, _| g.node_weight(a)),
        Some(weight::MEDIUM),
        "selected node uses medium weight"
    );

    let mut at_b = graph.read_with(cx, |g, _| g.node_bounds(b).unwrap().center());
    if let Some(sheet) = cx.debug_bounds("peek-sheet")
        && at_b.x >= sheet.left() - px(16.0)
    {
        let dx = (vp.left() + px(64.0)) - at_b.x;
        cx.simulate_event(gpui::ScrollEvent {
            position: blank,
            delta: gpui::ScrollDelta::Pixels(point(dx, px(0.0))),
            ..Default::default()
        });
        draw(cx);
        at_b = graph.read_with(cx, |g, _| g.node_bounds(b).unwrap().center());
    }
    cx.simulate_mouse_move(at_b, None::<MouseButton>, Modifiers::default());
    draw(cx);
    assert_eq!(
        graph.read_with(cx, |g, _| g.hovered().map(str::to_owned)),
        Some(b.clone())
    );
    assert_eq!(
        graph.read_with(cx, |g, _| g.node_weight(b)),
        Some(weight::REGULAR),
        "hovered sibling must stay regular"
    );
    assert_eq!(
        graph.read_with(cx, |g, _| g.node_weight(a)),
        Some(weight::MEDIUM),
        "selected node stays medium when another node is hovered"
    );
}

// ----- on a phone (docs/rust-rewrite/phone.md) ------------------------------

fn finger(cx: &mut VisualTestContext, phase: gpui::TouchPhase, at: gpui::Point<gpui::Pixels>) {
    let touch = gpui::TouchEvent {
        id: gpui::TouchId(1),
        phase,
        position: at,
        ..Default::default()
    };
    cx.update(|window, cx| window.dispatch_event(gpui::PlatformInput::Touch(touch), cx));
    draw(cx);
}

fn tap(cx: &mut VisualTestContext, what: &str) {
    let at = shown_at(cx, what).unwrap_or_else(|| panic!("no {what}"));
    finger(cx, gpui::TouchPhase::Started, at.center());
    finger(cx, gpui::TouchPhase::Ended, at.center());
}

fn hold(cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>) {
    finger(cx, gpui::TouchPhase::Started, at);
    cx.executor().advance_clock(Duration::from_millis(700));
    draw(cx);
    finger(cx, gpui::TouchPhase::Ended, at);
}

/// Nothing hovers on a phone: a row or a head held opens a card with what a
/// pointer brings up, the ＋ list is a card over the keyboard, and a tap on
/// a name opens it.
#[gpui::test]
fn on_a_phone_a_held_row_and_head_open_their_cards(cx: &mut TestAppContext) {
    let e = env();
    let [a, b, c] = [0, 1, 2].map(|ix| e.entries[ix].0.clone());
    pair(&e, &a, &b, "师徒", "directed");
    let made = relation(&e, "师徒").unwrap();
    let relation_id = made["id"].as_str().unwrap().to_owned();
    let row = made["rows"][0]["id"].as_str().unwrap().to_owned();
    let (rail, mut vcx, opened) = open(cx, &e);
    let cx = &mut vcx;
    cx.update(|_, cx| {
        dr_ui::touch::set_phone(true, cx);
        dr_ui::theme::set_reduce_motion(Some(true), cx);
        dr_ui::touch::set_room(47.0, 336.0, 336.0, cx);
    });
    cx.simulate_resize(size(px(341.), px(852.)));
    draw(cx);
    let row_at = shown_at(cx, &format!("relations-row-{row}")).unwrap();
    assert!(row_at.size.height >= px(44.) && row_at.right() <= px(341.));
    let chip = format!("relations-row-{row}-{a}-chip");
    assert!(shown_at(cx, &chip).unwrap().size.height >= px(40.));
    tap(cx, &chip);
    assert_eq!(*opened.borrow(), std::slice::from_ref(&a));

    // ＋ on the right, from the row's card: the list is whole over the
    // keyboard.
    hold(cx, row_at.center());
    assert_eq!(opened.borrow().len(), 1, "the finger lifted opens nothing");
    assert!(shown_at(cx, "relations-held-swap").is_some());
    tap(cx, "relations-held-add-right");
    assert!(shown_at(cx, "relations-held-card").is_none());
    assert_eq!(
        rail.read_with(cx, |r, _| r.picking().map(|(_, side)| side)),
        Some(RelationSide::Right)
    );
    let card = shown_at(cx, "relations-pick-card").unwrap();
    assert!(card.top() >= px(47.) && card.bottom() <= px(852. - 336.));
    rail.update_in(cx, |r, window, cx| r.pick(&c, window, cx));
    settle(&rail, cx);
    wait_for(cx, "the entry on the right", |cx| {
        rail.read_with(cx, |r, _| {
            rail_relation(r, "师徒").is_some_and(|r| r.rows[0].right.contains(&c))
        })
    });

    // Out of it again, then the row itself.
    hold(cx, row_at.center());
    tap(cx, &format!("relations-held-remove-{c}"));
    wait_for(cx, "the entry gone", |cx| {
        rail.read_with(cx, |r, _| {
            rail_relation(r, "师徒").is_some_and(|r| r.rows[0].right == [b.clone()])
        })
    });

    // The head's card adds a row, which shows its two ＋ at once.
    let head = shown_at(cx, &format!("relations-card-{relation_id}-head")).unwrap();
    assert!(head.size.height >= px(44.) && head.right() <= px(341.));
    let head = gpui::point(head.right() - px(8.), head.center().y);
    hold(cx, head);
    tap(cx, "relations-held-add-row");
    let draft = rail.read_with(cx, |r, _| r.drafts()[0].key);
    let add = shown_at(cx, &format!("relations-row-draft-{draft}-add-left")).unwrap();
    assert!(add.size.width >= px(40.));
    hold(cx, head);
    tap(cx, "relations-held-describe");
    assert!(rail.read_with(cx, |r, _| {
        (r.describe.as_ref()).is_some_and(|d| d.relation == relation_id)
    }));
}

/// On a phone there is no room beside the graph: a tap on a name brings its
/// own card up at the window's foot, and no page opens in a sheet.
#[gpui::test]
fn on_a_phone_a_name_brings_its_card_up_at_the_foot(cx: &mut TestAppContext) {
    let e = env();
    let [a, b] = [e.entries[0].0.clone(), e.entries[1].0.clone()];
    pair(&e, &a, &b, "RL 手机", "directed");
    cx.update(|cx| {
        dr_ui::touch::set_phone(true, cx);
        dr_ui::theme::set_reduce_motion(Some(true), cx);
    });
    // On its side.
    let (rail, mut cx, _) = open_filled_at(cx, &e, 852.0);
    let cx = &mut cx;
    rail.update(cx, |r, cx| r.set_graph_tab(true, cx));
    cx.simulate_resize(size(px(852.0), px(393.0)));
    let peek = rail.read_with(cx, |r, _| r.peek().cloned()).unwrap();
    rail.update(cx, |r, cx| r.toggle_peek(&a, cx));
    draw(cx);
    let card = cx.debug_bounds("peek-foot-card").expect("its card");
    assert!(card.left() >= px(0.0) && card.right() <= px(852.0));
    assert!(card.top() >= px(0.0) && card.bottom() <= px(393.0));
    assert!(cx.debug_bounds("peek-card").is_none());
    peek.read_with(cx, |peek, _| {
        assert!(!peek.is_beside() && !peek.sheet_active());
        assert_eq!(peek.subject(), Some(a.as_str()));
    });
    // A tap off it puts it away.
    cx.simulate_click(gpui::point(px(426.0), px(6.0)), gpui::Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("peek-foot-card").is_none());
    assert_eq!(
        peek.read_with(cx, |peek, _| peek.subject().map(str::to_owned)),
        None
    );
}

/// A phone's window, the graph of the relations filling it.
fn phone_graph(cx: &mut TestAppContext, e: &Env) -> (Entity<RelationsRail>, VisualTestContext) {
    cx.update(|cx| {
        dr_ui::touch::set_phone(true, cx);
        dr_ui::theme::set_reduce_motion(Some(true), cx);
    });
    let (rail, mut vcx, _) = open_filled_at(cx, e, 393.0);
    vcx.simulate_resize(size(px(393.0), px(700.0)));
    rail.update(&mut vcx, |r, cx| r.set_graph_tab(true, cx));
    draw(&mut vcx);
    until_still(&rail, &mut vcx);
    draw(&mut vcx);
    (rail, vcx)
}

/// Whether at least `least` by `least` of some name is in `view`.
fn a_name_in_sight(
    graph: &Entity<dr_view_relations::RelationGraph>,
    view: gpui::Bounds<gpui::Pixels>,
    least: f32,
    cx: &mut VisualTestContext,
) -> bool {
    graph.read_with(cx, |g, _| {
        g.simulation().nodes().iter().any(|n| {
            let name = g.node_bounds(&n.id).unwrap();
            let on = name.intersect(&view).size;
            let enough = |on: gpui::Pixels, long: gpui::Pixels| on > px(least).min(long) - px(0.1);
            enough(on.width, name.size.width) && enough(on.height, name.size.height)
        })
    })
}

/// One finger down at `from`, moved by `by` and lifted.
fn swipe(cx: &mut VisualTestContext, from: gpui::Point<gpui::Pixels>, by: (f32, f32)) {
    use gpui::{TouchPhase, point};
    let to = from + point(px(by.0), px(by.1));
    finger(cx, TouchPhase::Started, from);
    drag_on(cx, from, to);
    finger(cx, TouchPhase::Ended, to);
    cx.update(dr_ui::touch::stop_coasting);
    draw(cx);
}

/// The finger already down moves from `from` to `to`.
fn drag_on(
    cx: &mut VisualTestContext,
    from: gpui::Point<gpui::Pixels>,
    to: gpui::Point<gpui::Pixels>,
) {
    for i in 1..=8 {
        finger(
            cx,
            gpui::TouchPhase::Moved,
            from + (to - from) * (i as f32 / 8.0),
        );
    }
}

/// Two fingers down at `from`, their middle going to `to`, what is between
/// them getting `times` as large.
fn spread(
    cx: &mut VisualTestContext,
    from: gpui::Point<gpui::Pixels>,
    to: gpui::Point<gpui::Pixels>,
    times: f32,
) {
    use gpui::TouchPhase::{Ended, Moved, Started};
    let mut send = |phase, position, delta| {
        cx.simulate_event(gpui::PinchEvent {
            position,
            delta,
            phase,
            ..Default::default()
        });
        draw(cx);
    };
    send(Started, from, 0.0);
    for i in 1..=8 {
        let at = from + (to - from) * (i as f32 / 8.0);
        send(Moved, at, times.powf(1.0 / 8.0) - 1.0);
    }
    send(Ended, to, 0.0);
}

/// Upright a phone has the graph over the whole window, not the list, and
/// its names are read as it opens.
#[gpui::test]
fn on_a_phone_the_graph_has_the_whole_window_and_can_be_read(cx: &mut TestAppContext) {
    let e = env();
    for ix in 1..e.entries.len().min(9) {
        pair(&e, &e.entries[0].0, &e.entries[ix].0, "手机", "directed");
    }
    let (rail, mut cx) = phone_graph(cx, &e);
    let cx = &mut cx;
    let view = cx.debug_bounds("relations-graph-viewport").unwrap();
    assert_eq!((view.left(), view.size.width), (px(0.0), px(393.0)));
    assert!(view.size.height >= px(690.0), "{view:?}");
    let first = rail.read_with(cx, |r, _| {
        let cards = r.cards();
        let of = cards.iter().find_map(|c| c.relation.as_ref()).unwrap();
        format!("relations-card-{}-head", of.id)
    });
    assert!(shown_at(cx, &first).is_none());
    let graph = rail.read_with(cx, |r, _| r.graph().clone());
    let zoom = graph.read_with(cx, |g, _| g.zoom());
    assert!((0.9..=1.15).contains(&zoom), "{zoom}");
    let hub = graph
        .read_with(cx, |g, _| g.node_bounds(&e.entries[0].0))
        .unwrap();
    assert!(view.intersects(&hub), "the name most are tied to: {hub:?}");
    // The relations and the buttons stand at its foot, in the window.
    for what in ["relations-graph-legend", "relations-graph-zoom"] {
        let at = cx.debug_bounds(what).unwrap_or_else(|| panic!("{what}"));
        assert!(at.left() >= view.left() && at.right() <= view.right());
        assert!(at.bottom() <= view.bottom(), "{what}: {at:?}");
    }

    // Half the window: the graph still, in the width there is.
    cx.simulate_resize(size(px(341.0), px(700.0)));
    rail.update(cx, |r, cx| r.set_fill_width(None, cx));
    draw(cx);
    let half = cx.debug_bounds("relations-graph-viewport").unwrap();
    assert_eq!((half.left(), half.size.width), (px(0.0), px(341.0)));
    for what in ["relations-graph-legend", "relations-graph-zoom"] {
        let at = cx.debug_bounds(what).unwrap_or_else(|| panic!("{what}"));
        assert!(at.left() >= px(0.0) && at.right() <= px(341.0), "{what}");
    }
    // The list is the other Tab, half the window or all of it.
    rail.update(cx, |r, cx| r.set_graph_tab(false, cx));
    draw(cx);
    assert!(cx.debug_bounds("relations-graph-viewport").is_none());
    assert!(shown_at(cx, &first).is_some());
    cx.simulate_resize(size(px(393.0), px(700.0)));
    rail.update(cx, |r, cx| r.set_fill_width(Some(393.0), cx));
    draw(cx);
    assert!(cx.debug_bounds("relations-graph-viewport").is_none());
    assert!(shown_at(cx, &first).is_some());
}

/// The panel as the shell has it: its head over it.
struct Headed(Entity<dr_view_relations::RailHead>, Entity<RelationsRail>);

impl gpui::Render for Headed {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        let head = div().flex_none().h(px(52.0)).child(self.0.clone());
        let rail = div().flex_1().min_h_0().child(self.1.clone());
        div().size_full().flex().flex_col().child(head).child(rail)
    }
}

/// The head: the list or the graph, and the field that looks for relations
/// over the whole row while it is written in.
#[gpui::test]
fn on_a_phone_the_head_turns_the_list_into_the_graph_and_looks_for_relations(
    cx: &mut TestAppContext,
) {
    let e = env();
    pair(&e, &e.entries[0].0, &e.entries[1].0, "手机", "directed");
    cx.update(|cx| {
        dr_ui::touch::set_phone(true, cx);
        dr_ui::theme::set_reduce_motion(Some(true), cx);
    });
    init(cx, Services::default());
    let (lib, book) = (e.ws.clone(), Rc::new(Book::load(&e.ws, &e.book).unwrap()));
    let window = cx.add_window(move |window, cx| {
        let rail =
            cx.new(|cx| RelationsRail::new(WeakEntity::new_invalid(), Some(lib), book, window, cx));
        let head = cx.new(|cx| dr_view_relations::RailHead::new(rail.clone(), cx));
        Headed(head, rail)
    });
    let rail = window.root(cx).unwrap().read_with(cx, |it, _| it.1.clone());
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    let cx = &mut vcx;
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(341.0), px(700.0)));
    settle(&rail, cx);
    draw(cx);
    let at = |cx: &mut VisualTestContext, what: &'static str| {
        cx.debug_bounds(what).unwrap_or_else(|| panic!("{what}"))
    };
    let tap = |cx: &mut VisualTestContext, what: &'static str| {
        let at = at(cx, what).center();
        finger(cx, gpui::TouchPhase::Started, at);
        finger(cx, gpui::TouchPhase::Ended, at);
        draw(cx);
        draw(cx);
    };
    let whole = [
        "relations-tabs-列表",
        "relations-tabs-关系图",
        "relations-find",
    ];
    let mut right = px(0.0);
    for what in whole {
        let at = at(cx, what);
        assert!(
            at.left() >= right && at.right() <= px(341.0),
            "{what}: {at:?}"
        );
        right = at.right();
    }
    tap(cx, "relations-tabs-关系图");
    let graph = at(cx, "relations-graph-viewport");
    assert_eq!((graph.left(), graph.size.width), (px(0.0), px(341.0)));

    // The field has the row, and what it looks for is looked for in both.
    tap(cx, "relations-find");
    assert!(cx.debug_bounds("relations-tabs-列表").is_none());
    assert!(at(cx, "relations-find-field").size.width > px(230.0));
    cx.simulate_input("nothing is called this");
    draw(cx);
    let looks = |cx: &mut VisualTestContext| rail.read_with(cx, |r, _| r.filter_query().to_owned());
    assert_eq!(looks(cx), "nothing is called this");
    // Done, all of them are there again, and so are the Tabs.
    tap(cx, "relations-find-done");
    assert_eq!(looks(cx), "");
    assert!(cx.debug_bounds("relations-tabs-列表").is_some());

    // The system's way back is the same.
    tap(cx, "relations-find");
    cx.simulate_input("手机");
    draw(cx);
    assert!(cx.update(dr_ui::touch::back));
    draw(cx);
    assert_eq!(looks(cx), "");
    assert!(cx.debug_bounds("relations-tabs-列表").is_some());

    // Off the field, what it looks for stays and the Tabs are back.
    tap(cx, "relations-find");
    cx.simulate_input("手机");
    draw(cx);
    cx.update(|window, cx| window.blur(cx));
    draw(cx);
    draw(cx);
    assert_eq!(looks(cx), "手机");
    assert!(cx.debug_bounds("relations-tabs-列表").is_some());
    tap(cx, "relations-tabs-列表");
    assert!(cx.debug_bounds("relations-graph-viewport").is_none());
    assert!(!rail.read_with(cx, |r, _| r.graph_tab()));
}

/// A row to be seen brings the list, once: one that is gone meanwhile does
/// not keep the graph away.
#[gpui::test]
fn on_a_phone_a_row_to_be_seen_brings_the_list(cx: &mut TestAppContext) {
    let e = env();
    pair(&e, &e.entries[0].0, &e.entries[1].0, "手机", "directed");
    let (rail, mut cx) = phone_graph(cx, &e);
    let cx = &mut cx;
    let graph = |cx: &mut VisualTestContext| rail.read_with(cx, |r, _| r.graph_tab());
    let ask = |cx: &mut VisualTestContext, row: &str| {
        cx.update(|_, cx| dr_shell::relations::request_reveal(&e.book, row, cx));
        draw(cx);
        draw(cx);
    };
    let made = rail.read_with(cx, |r, _| {
        rail_relation(r, "手机").unwrap().rows[0].id.clone()
    });
    ask(cx, &made);
    assert!(!graph(cx));
    assert_eq!(
        rail.read_with(cx, |r, _| r.flashing().map(str::to_owned)),
        Some(made)
    );
    rail.update(cx, |r, cx| r.set_graph_tab(true, cx));
    draw(cx);
    assert!(graph(cx));
    ask(cx, "no such row");
    assert!(!graph(cx));
    rail.update(cx, |r, cx| r.set_graph_tab(true, cx));
    draw(cx);
    draw(cx);
    assert!(graph(cx), "it is there again");
    assert!(cx.debug_bounds("relations-graph-viewport").is_some());
}

/// The Tab a phone was left at is there the next time; ＋ and a row to be
/// seen bring the list.
#[gpui::test]
fn on_a_phone_the_relations_tab_is_kept(cx: &mut TestAppContext) {
    let e = env();
    pair(&e, &e.entries[0].0, &e.entries[1].0, "手机", "directed");
    let (rail, mut cx) = phone_graph(cx, &e);
    let cx = &mut cx;
    let again = |cx: &mut VisualTestContext| {
        let (lib, book) = (e.ws.clone(), Rc::new(Book::load(&e.ws, &e.book).unwrap()));
        cx.update(|window, cx| {
            cx.new(|cx| RelationsRail::new(WeakEntity::new_invalid(), Some(lib), book, window, cx))
                .read(cx)
                .graph_tab()
        })
    };
    assert!(again(cx));
    cx.update(|window, cx| rail.update(cx, |r, cx| r.new_card(window, cx)));
    draw(cx);
    assert!(!rail.read_with(cx, |r, _| r.graph_tab()));
    assert!(cx.debug_bounds("relations-graph-viewport").is_none());
    assert_eq!(rail.read_with(cx, |r, _| r.fill_width()), Some(393.0));
    assert!(!again(cx));
}

#[gpui::test]
fn on_a_phone_fingers_move_the_graph_and_look_nearer(cx: &mut TestAppContext) {
    use gpui::point;
    let e = env();
    let [a, b] = [e.entries[0].0.clone(), e.entries[1].0.clone()];
    pair(&e, &a, &b, "手指", "directed");
    let (rail, mut cx) = phone_graph(cx, &e);
    let cx = &mut cx;
    let graph = rail.read_with(cx, |r, _| r.graph().clone());
    let view = cx.debug_bounds("relations-graph-viewport").unwrap();
    let looks = |cx: &mut VisualTestContext| graph.read_with(cx, |g, _| (g.pan(), g.zoom()));
    let start = looks(cx);
    let paper = view.origin + point(px(40.0), px(60.0));
    swipe(cx, paper, (70.0, -30.0));
    let ((x, y), zoom) = looks(cx);
    assert!((x - start.0.0 - 70.0).abs() < 1.0 && (y - start.0.1 + 30.0).abs() < 1.0);
    assert_eq!(zoom, start.1);

    // The place between two fingers goes with them, whatever it is on.
    let at = graph
        .read_with(cx, |g, _| g.node_bounds(&a))
        .unwrap()
        .center();
    let to = at + point(px(-20.0), px(25.0));
    let under = |cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>| {
        let ((x, y), zoom) = looks(cx);
        let from = at - view.center();
        (
            (f32::from(from.x) - x) / zoom,
            (f32::from(from.y) - y) / zoom,
        )
    };
    let there = under(cx, at);
    spread(cx, at, to, 1.5);
    let here = under(cx, to);
    assert!(
        (looks(cx).1 / start.1 - 1.5).abs() < 0.01,
        "{:?}",
        looks(cx)
    );
    assert!((here.0 - there.0).abs() < 0.5 && (here.1 - there.1).abs() < 0.5);
    assert!(cx.debug_bounds("peek-foot-card").is_none());

    // As far as the desktop's and no further, and some name is in sight.
    for (times, end) in [(60.0, 2.4), (0.005, 0.4)] {
        spread(cx, paper, view.center(), times);
        assert_eq!(looks(cx).1, end);
        assert!(a_name_in_sight(&graph, view, 40.0, cx), "at {end}");
    }

    // What stands over it is not it.
    let before = looks(cx);
    for what in ["relations-graph-legend", "relations-graph-zoom"] {
        let on = cx.debug_bounds(what).unwrap().center();
        spread(cx, on, on, 1.5);
        swipe(cx, on, (-60.0, 0.0));
    }
    assert_eq!(looks(cx), before);
    // The last button is the way back.
    let row = cx.debug_bounds("relations-graph-zoom").unwrap();
    let home = point(row.right() - px(20.0), row.center().y);
    finger(cx, gpui::TouchPhase::Started, home);
    finger(cx, gpui::TouchPhase::Ended, home);
    let ((x, y), zoom) = looks(cx);
    assert!((zoom - start.1).abs() < 0.001, "{zoom} {start:?}");
    assert!((x - start.0.0).abs() < 1.0 && (y - start.0.1).abs() < 1.0);
}

/// Pushed about while it is empty, the graph still shows the first names that
/// come.
#[gpui::test]
fn on_a_phone_the_first_names_come_into_an_empty_graph_that_was_pushed(cx: &mut TestAppContext) {
    use gpui::point;
    let e = env();
    for kind in call(&e.ws, "relation_type.list", json!({"book": e.book}))
        .as_array()
        .unwrap()
    {
        call(
            &e.ws,
            "relation_type.delete",
            json!({"book": e.book, "id": kind["id"]}),
        );
    }
    let (rail, mut cx) = phone_graph(cx, &e);
    let cx = &mut cx;
    let graph = rail.read_with(cx, |r, _| r.graph().clone());
    let view = cx.debug_bounds("relations-graph-viewport").unwrap();
    assert!(graph.read_with(cx, |g, _| g.simulation().nodes().is_empty()));
    for _ in 0..3 {
        swipe(cx, view.origin + point(px(40.0), px(60.0)), (300.0, 200.0));
    }
    let [a, b] = [e.entries[0].0.clone(), e.entries[1].0.clone()];
    pair(&e, &a, &b, "手指", "directed");
    wait_for(cx, "the names", |cx| {
        graph.read_with(cx, |g, _| g.simulation().nodes().len() == 2)
    });
    until_still(&rail, cx);
    draw(cx);
    for id in [&a, &b] {
        let name = graph.read_with(cx, |g, _| g.node_bounds(id)).unwrap();
        assert!(view.contains(&name.center()), "{name:?} {view:?}");
    }
}

#[gpui::test]
fn on_a_phone_some_name_stays_in_sight_however_far_the_graph_is_pushed(cx: &mut TestAppContext) {
    use gpui::point;
    let e = env();
    let [a, b] = [e.entries[0].0.clone(), e.entries[1].0.clone()];
    pair(&e, &a, &b, "推远", "directed");
    let (rail, mut cx) = phone_graph(cx, &e);
    let cx = &mut cx;
    let graph = rail.read_with(cx, |r, _| r.graph().clone());
    let view = cx.debug_bounds("relations-graph-viewport").unwrap();
    for way in [(1.0, 1.0), (-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0)] {
        for _ in 0..8 {
            let from = view.center() - point(px(way.0 * 150.0), px(way.1 * 200.0));
            swipe(cx, from, (way.0 * 300.0, way.1 * 400.0));
        }
        assert!(a_name_in_sight(&graph, view, 40.0, cx), "pushed {way:?}");
    }
}

#[gpui::test]
fn on_a_phone_a_tapped_name_shows_its_card_and_a_held_one_is_carried(cx: &mut TestAppContext) {
    use gpui::{TouchPhase, point};
    let e = env();
    let [a, b] = [e.entries[0].0.clone(), e.entries[1].0.clone()];
    pair(&e, &a, &b, "拿走", "directed");
    let (rail, mut cx) = phone_graph(cx, &e);
    let cx = &mut cx;
    let graph = rail.read_with(cx, |r, _| r.graph().clone());
    let peek = rail.read_with(cx, |r, _| r.peek().cloned()).unwrap();
    let on = |cx: &mut VisualTestContext, id: &str| {
        graph.read_with(cx, |g, _| g.node_bounds(id)).unwrap()
    };
    let looks = |cx: &mut VisualTestContext| graph.read_with(cx, |g, _| (g.pan(), g.zoom()));
    let start = looks(cx);

    // A finger is not as fine as a name: just over it is on it.
    let name = on(cx, &a);
    let at = point(name.center().x, name.top() - px(6.0));
    finger(cx, TouchPhase::Started, at);
    finger(cx, TouchPhase::Ended, at);
    let card = cx.debug_bounds("peek-foot-card").expect("its card");
    assert!(card.left() >= px(0.0) && card.right() <= px(393.0));
    assert!(card.bottom() <= px(700.0));
    assert_eq!(
        peek.read_with(cx, |peek, _| peek.subject().map(str::to_owned)),
        Some(a.clone())
    );
    assert_eq!(looks(cx), start, "the graph stays under it");
    // Two fingers on the card and beside it are not the graph's.
    spread(cx, card.center(), card.center(), 1.5);
    spread(cx, point(px(60.0), px(60.0)), card.center(), 1.5);
    assert_eq!(looks(cx), start);
    finger(cx, TouchPhase::Started, point(px(190.0), px(8.0)));
    finger(cx, TouchPhase::Ended, point(px(190.0), px(8.0)));
    assert!(cx.debug_bounds("peek-foot-card").is_none());

    // Held, it lights with its links; then it goes where the finger goes.
    let from = on(cx, &b).center();
    let to = from + point(px(-50.0), px(-90.0));
    finger(cx, TouchPhase::Started, from);
    cx.executor().advance_clock(Duration::from_millis(700));
    draw(cx);
    let lit =
        |cx: &mut VisualTestContext| graph.read_with(cx, |g, _| g.hovered().map(str::to_owned));
    assert_eq!(lit(cx), Some(b.clone()));
    drag_on(cx, from, to);
    let there = on(cx, &b).center();
    assert!((there - to).magnitude() < 4.0, "{there:?} {to:?}");
    finger(cx, TouchPhase::Ended, to);
    draw(cx);
    assert_eq!(lit(cx), None, "nothing is lit once it is off");
    assert_eq!(looks(cx), start, "the paper stood still");
    assert!(cx.debug_bounds("peek-foot-card").is_none());

    // A second finger comes down: the first is taken away, the name let go
    // of, and the two look nearer.
    let from = on(cx, &b).center();
    finger(cx, TouchPhase::Started, from);
    cx.executor().advance_clock(Duration::from_millis(700));
    draw(cx);
    drag_on(cx, from, from + point(px(30.0), px(20.0)));
    finger(cx, TouchPhase::Cancelled, from + point(px(30.0), px(20.0)));
    until_still(&rail, cx);
    draw(cx);
    assert_eq!((lit(cx), looks(cx)), (None, start));
    let name = on(cx, &b);
    spread(cx, name.center(), name.center(), 1.2);
    assert!((looks(cx).1 / start.1 - 1.2).abs() < 0.01);
    let near = on(cx, &b).center();
    assert!((near - name.center()).magnitude() < 1.0, "it stays there");
    let start = looks(cx);

    // Held where there is no name, nothing happens.
    let corner = view_corner(cx);
    hold(cx, corner);
    assert_eq!((lit(cx), looks(cx)), (None, start));
}

fn view_corner(cx: &mut VisualTestContext) -> gpui::Point<gpui::Pixels> {
    let view = cx.debug_bounds("relations-graph-viewport").unwrap();
    view.origin + gpui::point(px(12.0), px(12.0))
}

/// Nothing to draw: the page says what the desktop's says, and there is
/// nothing to look nearer at.
#[gpui::test]
fn on_a_phone_a_graph_of_nothing_has_nothing_over_it(cx: &mut TestAppContext) {
    let e = env();
    let (rail, mut cx) = phone_graph(cx, &e);
    let cx = &mut cx;
    rail.update(cx, |r, cx| r.set_filter_query("没有这样的关系", cx));
    draw(cx);
    assert!(rail.read_with(cx, |r, _| r.cards().is_empty()));
    assert!(cx.debug_bounds("relations-graph-viewport").is_some());
    for what in ["relations-graph-legend", "relations-graph-zoom"] {
        assert!(cx.debug_bounds(what).is_none(), "{what}");
    }
}
