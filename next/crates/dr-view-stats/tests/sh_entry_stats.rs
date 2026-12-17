//! r1217 SH (2026-12-17): three of 0.1's entry statistics. A prose's
//! sentences and share of dialogue (`prose.shape`'s reading, 0.1's
//! 「段落 / 句」「对白比」); for an entry with entries attached, what their
//! prose mentions most (0.1's 「本线核心要素」); for an entry with entries
//! living under it, where those are mentioned (0.1's 「故事线分布」, r1217
//! SH2: the entries whose prose mentions them, by the entry each of those
//! is attached to; m20-stats.md).
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

use dr_doc::prose::BorrowedProse;
use dr_model::{DocId, kind::EntityKind, v3::EntityLinkV3};
use dr_store::{OpenDoc, Origin};
use dr_view_stats::{
    v3::{self, Scope},
    v3_panel,
};
use dr_workspace::{Actor, Workspace};
use gpui::{
    Context, ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext, Window,
    px, size,
};
use serde_json::{Value, json};

fn fixture() -> (tempfile::TempDir, Workspace, String) {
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
    for doc in store.docs(Some(&book), None).unwrap() {
        store.reindex_doc(&doc.doc_id).unwrap();
    }
    store.close().unwrap();
    let ws = Workspace::open_dir(dir.path(), "0.2.0-dev").unwrap();
    (dir, ws, book)
}

fn call(ws: &Workspace, name: &str, input: Value) -> Value {
    ws.call(&Actor::User, name, input)
        .unwrap_or_else(|e| panic!("{name}: {e}"))["output"]
        .clone()
}

struct Root {
    book: String,
    scope: Scope,
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        let panel = v3_panel::panel(
            "sh-stats",
            &self.book,
            self.scope.clone(),
            dr_i18n::Locale::ZhCn,
            dr_i18n::Platform::Mac,
            None,
            cx,
        );
        gpui::div().size_full().child(panel)
    }
}

fn wait(cx: &mut VisualTestContext, what: &str, done: impl Fn(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The book's entries as the stats read them: titles, parents, memberships.
struct Shape {
    entries: Vec<(String, String, Option<String>, bool)>,
    memberships: Vec<(String, String)>,
}

fn book_shape(ws: &Workspace, book: &str) -> Shape {
    let entries = call(ws, "entry.list", json!({"book": book, "all": true}));
    let entries = entries["entries"]
        .as_array()
        .or_else(|| entries.as_array())
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["id"].as_str().unwrap().to_owned(),
                e["title"].as_str().unwrap_or_default().to_owned(),
                e["parent"].as_str().map(str::to_owned),
                e["level"].as_bool().unwrap_or(false),
            )
        })
        .collect();
    let memberships = call(ws, "membership.list", json!({"book": book}));
    let memberships = memberships["memberships"]
        .as_array()
        .or_else(|| memberships.as_array())
        .unwrap()
        .iter()
        .map(|m| {
            (
                m["host"].as_str().unwrap().to_owned(),
                m["member"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    Shape {
        entries,
        memberships,
    }
}

/// A level of three entries (Alpha, Beta, Gamma) mentioned from four new
/// chapters on the seed's two lines: 一 is on both with the first as its
/// primary and mentions Alpha and Beta; 二 is on both with no primary and
/// mentions Beta; 三 is attached nowhere and mentions Alpha; 四 has the
/// first as its primary and mentions Alpha. Gamma is mentioned nowhere,
/// and neither is the one entry of a second, quiet level.
struct Mentioned {
    level: String,
    quiet: String,
    first: String,
    second: String,
}

fn mentioned(ws: &Workspace, book: &str) -> Mentioned {
    let shape = book_shape(ws, book);
    let mut lines: Vec<String> = shape.memberships.iter().map(|m| m.0.clone()).collect();
    lines.sort();
    lines.dedup();
    let (first, second) = (lines[0].clone(), lines[1].clone());
    let chapter = v3::load(ws, book, Scope::Book).unwrap().manuscript[0]
        .entry
        .clone()
        .unwrap();
    let list = call(ws, "entry.list", json!({"book": book, "all": true}));
    let row = list
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == chapter.as_str())
        .unwrap();
    let (template, manuscript) = (row["template"].clone(), row["parent"].clone());
    let create = |input: Value| {
        let mut input = input;
        input["book"] = json!(book);
        call(ws, "entry.create", input)["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let level = create(json!({"title": "SH2 level", "level": true}));
    let [alpha, beta, _gamma] = ["Alpha", "Beta", "Gamma"]
        .map(|t| create(json!({"parent": level, "title": t, "auto_link": false})));
    let quiet = create(json!({"title": "SH2 quiet", "level": true}));
    create(json!({"parent": quiet, "title": "Delta", "auto_link": false}));
    let chapter = |place: (&str, &str), title: &str, text: &str| {
        let mut input = json!({"template": template, "title": title,
            "bodies": {"mod-prose": text}});
        input[place.0] = json!(place.1);
        create(input)
    };
    let manuscript = manuscript.as_str().unwrap();
    let one = chapter(("host", &first), "SH2 一", "Alpha Beta");
    let two = chapter(("parent", manuscript), "SH2 二", "Beta");
    let three = chapter(("parent", manuscript), "SH2 三", "Alpha");
    let four = chapter(("host", &first), "SH2 四", "Alpha");
    for (host, member) in [(&second, &one), (&first, &two), (&second, &two)] {
        call(
            ws,
            "membership.add",
            json!({"book": book, "host": host, "member": member}),
        );
    }
    for (entry, at, target) in [
        (&one, 0..5, &alpha),
        (&one, 6..10, &beta),
        (&two, 0..4, &beta),
        (&three, 0..5, &alpha),
        (&four, 0..5, &alpha),
    ] {
        let doc = format!("body:{entry}/mod-prose");
        let id = DocId::parse(&doc).unwrap();
        let target = target.clone();
        ws.library()
            .open_doc(&doc, OpenDoc::Existing)
            .unwrap()
            .write(Origin::User, move |d| {
                BorrowedProse::new(d, &id)
                    .unwrap()
                    .txn()
                    .link_entity_v3(
                        at,
                        &EntityLinkV3 {
                            target,
                            kind: EntityKind::Entry,
                            module: None,
                            block: None,
                            end_block: None,
                            manual: true,
                        },
                    )
                    .unwrap();
            })
            .unwrap();
        ws.library().reindex_doc(&doc).unwrap();
    }
    // The primaries are as described: set by making it on a line, never by
    // attaching it afterwards.
    let list = call(ws, "entry.list", json!({"book": book, "all": true}));
    let primary = |id: &str| {
        list.as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == id)
            .unwrap()["primary"]
            .as_str()
            .map(str::to_owned)
    };
    assert_eq!(primary(&one).as_ref(), Some(&first));
    assert_eq!(primary(&two), None);
    assert_eq!(primary(&three), None);
    assert_eq!(primary(&four).as_ref(), Some(&first));
    Mentioned {
        level,
        quiet,
        first,
        second,
    }
}

/// The data: sentences and dialogue are `prose.shape`'s numbers; the core
/// is the sum of what the attached entries mention, most first; the
/// distribution counts, for each line, the entries living under the level
/// that the prose of the entries on it mentions.
#[test]
fn the_three_read_what_0_1_read() {
    let (_dir, ws, book) = fixture();
    let shape = book_shape(&ws, &book);
    let book_data = v3::load(&ws, &book, Scope::Book).unwrap();
    let chapter = book_data.manuscript[0].clone();
    let one = v3::load(
        &ws,
        &book,
        Scope::Entry {
            id: chapter.entry.clone().unwrap(),
            module: Some("mod-prose".into()),
        },
    )
    .unwrap();
    let read = call(&ws, "prose.shape", json!({"doc": chapter.id}));
    let s = one.shape.expect("a chapter's prose read");
    assert!(s.sentences > 0);
    assert_eq!(Value::from(s.sentences), read["sentences"]);
    assert_eq!(Value::from(s.dialogue), read["dialogue"]);

    // The core of an entry with entries attached.
    let host = shape
        .entries
        .iter()
        .map(|e| &e.0)
        .find(|id| {
            shape.memberships.iter().any(|(h, m)| {
                h == *id
                    && !v3::load(
                        &ws,
                        &book,
                        Scope::Entry {
                            id: m.clone(),
                            module: None,
                        },
                    )
                    .unwrap()
                    .outbound_links
                    .is_empty()
            })
        })
        .expect("an entry whose attached entries mention others")
        .clone();
    let mut expected: BTreeMap<String, u32> = BTreeMap::new();
    for (_, member) in shape.memberships.iter().filter(|(h, _)| *h == host) {
        let m = v3::load(
            &ws,
            &book,
            Scope::Entry {
                id: member.clone(),
                module: None,
            },
        )
        .unwrap();
        for r in m.outbound_links.iter().filter(|r| r.entry_id != host) {
            *expected.entry(r.entry_id.clone()).or_default() += r.count;
        }
    }
    let data = v3::load(
        &ws,
        &book,
        Scope::Entry {
            id: host.clone(),
            module: None,
        },
    )
    .unwrap();
    assert!(!data.core.is_empty());
    assert!(data.core.len() <= v3::CORE_ROWS);
    assert!(
        data.core.windows(2).all(|w| w[0].count >= w[1].count),
        "most first"
    );
    for r in &data.core {
        assert_eq!(Some(&r.count), expected.get(&r.entry_id), "{}", r.title);
    }
    assert_eq!(data.core[0].count, *expected.values().max().unwrap());

    // The distribution of a level whose entries are mentioned: for each
    // mention, the line of the entry it is in (its primary, else every
    // line it is on), each entry under the level once per line; mentioned
    // only where nothing is attached, the last row.
    let m = mentioned(&ws, &book);
    let rows = |level: &str| {
        v3::load(
            &ws,
            &book,
            Scope::Entry {
                id: level.to_owned(),
                module: None,
            },
        )
        .unwrap()
        .distribution
        .map(|d| {
            let hosts: Vec<(String, u32)> =
                d.hosts.into_iter().map(|r| (r.entry_id, r.count)).collect();
            (hosts, d.unattached)
        })
    };
    // 一 on both lines, primary the first: Alpha and Beta on the first only.
    // 二 on both, no primary: Beta on both. 四 primary the first: Alpha
    // again, still one. 三 attached nowhere: Alpha. Gamma nowhere.
    assert_eq!(
        rows(&m.level),
        Some((vec![(m.first.clone(), 2), (m.second.clone(), 1)], 1))
    );
    // A level none of whose entries is mentioned has no distribution.
    assert_eq!(rows(&m.quiet), None);
    ws.close();
}

/// Drawn on the entry's statistics: the 「段落 / 句」 and 「对白比」 rows for
/// a chapter, the core for an entry with entries attached, the distribution
/// for a level with its last row 「未归属」. Before 2026-12-17 none of them
/// were.
#[gpui::test]
fn the_three_are_drawn(cx: &mut TestAppContext) {
    let (_dir, ws, book) = fixture();
    let shape = book_shape(&ws, &book);
    let book_data = v3::load(&ws, &book, Scope::Book).unwrap();
    let chapter = book_data.manuscript[0].entry.clone().unwrap();
    let host = shape
        .memberships
        .iter()
        .map(|(h, _)| h.clone())
        .find(|h| {
            !v3::load(
                &ws,
                &book,
                Scope::Entry {
                    id: h.clone(),
                    module: None,
                },
            )
            .unwrap()
            .core
            .is_empty()
        })
        .expect("an entry with a core");
    let level = mentioned(&ws, &book).level;

    cx.executor().allow_parking();
    cx.update(|cx| dr_view_stats::init(Some(ws.clone()), cx));
    let shown = book.clone();
    let (root, cx) = cx.add_window_view(move |_, _| Root {
        book: shown,
        scope: Scope::Entry {
            id: chapter,
            module: Some("mod-prose".into()),
        },
    });
    cx.simulate_resize(size(px(340.0), px(2400.0)));
    wait(cx, "the chapter's rows", |cx| {
        cx.debug_bounds("stats-paragraph-sentence").is_some()
            && cx.debug_bounds("stats-dialogue-ratio").is_some()
    });
    for (scope, selectors) in [
        (host, &["stats-core-entries"][..]),
        (
            level,
            &[
                "stats-membership-distribution",
                "stats-distribution-unattached",
            ][..],
        ),
    ] {
        root.update(cx, |r, cx| {
            r.scope = Scope::Entry {
                id: scope,
                module: None,
            };
            cx.notify();
        });
        wait(cx, selectors[0], |cx| {
            selectors.iter().all(|s| cx.debug_bounds(s).is_some())
        });
    }
    cx.update(|_, cx| dr_view_stats::release(cx));
}
