//! r1217 SH (2026-12-17): three of 0.1's entry statistics. A prose's
//! sentences and share of dialogue (`prose.shape`'s reading, 0.1's
//! 「段落 / 句」「对白比」); for an entry with entries attached, what their
//! prose mentions most (0.1's 「本线核心要素」); for an entry with entries
//! living under it, which entries those are attached to (in place of
//! 0.1's 「故事线分布」, which counted by mentions; m20-stats.md).
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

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

/// The data: sentences and dialogue are `prose.shape`'s numbers; the core
/// is the sum of what the attached entries mention, most first; the
/// distribution counts, for each host, the entries living under the level
/// that are attached to it.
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

    // The distribution of a level whose entries are attached somewhere.
    let level = shape
        .entries
        .iter()
        .filter(|e| e.3)
        .find(|e| {
            shape.entries.iter().any(|c| {
                c.2.as_deref() == Some(e.0.as_str())
                    && shape.memberships.iter().any(|(_, m)| *m == c.0)
            })
        })
        .expect("a level whose entries are attached")
        .0
        .clone();
    let children: Vec<&String> = shape
        .entries
        .iter()
        .filter(|c| c.2.as_deref() == Some(level.as_str()))
        .map(|c| &c.0)
        .collect();
    let mut hosts: BTreeMap<String, u32> = BTreeMap::new();
    let mut unattached = 0;
    for c in &children {
        let mine: Vec<_> = shape.memberships.iter().filter(|(_, m)| m == *c).collect();
        unattached += usize::from(mine.is_empty());
        for (h, _) in mine {
            *hosts.entry(h.clone()).or_default() += 1;
        }
    }
    let data = v3::load(
        &ws,
        &book,
        Scope::Entry {
            id: level,
            module: None,
        },
    )
    .unwrap();
    let dist = data.distribution.expect("where its entries are attached");
    assert_eq!(dist.unattached, unattached);
    assert_eq!(
        dist.hosts
            .iter()
            .map(|r| (r.entry_id.clone(), r.count))
            .collect::<BTreeMap<_, _>>(),
        hosts
    );
    assert!(
        dist.hosts.windows(2).all(|w| w[0].count >= w[1].count),
        "most first"
    );
    ws.close();
}

/// Drawn on the entry's statistics: the 「段落 / 句」 and 「对白比」 rows for
/// a chapter, the core for an entry with entries attached, the distribution
/// for a level. Before 2026-12-17 none of them were.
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
    let level = shape
        .entries
        .iter()
        .filter(|e| e.3)
        .map(|e| e.0.clone())
        .find(|id| {
            v3::load(
                &ws,
                &book,
                Scope::Entry {
                    id: id.clone(),
                    module: None,
                },
            )
            .unwrap()
            .distribution
            .is_some()
        })
        .expect("a level with a distribution");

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
    for (scope, selector) in [
        (host, "stats-core-entries"),
        (level, "stats-membership-distribution"),
    ] {
        root.update(cx, |r, cx| {
            r.scope = Scope::Entry {
                id: scope,
                module: None,
            };
            cx.notify();
        });
        wait(cx, selector, |cx| cx.debug_bounds(selector).is_some());
    }
    cx.update(|_, cx| dr_view_stats::release(cx));
}
