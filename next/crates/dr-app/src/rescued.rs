//! Tells the author when a merge saved entries another device was putting
//! into an entry that was deleted for good
//! ([`dr_workspace::Workspace::take_rescued`]): where they are now. And when
//! changes could not be saved because their entry was deleted for good
//! ([`dr_workspace::Workspace::take_lost`]).

use std::collections::BTreeMap;
use std::path::PathBuf;

use dr_i18n::keys;
use dr_shell::notifications::{Notifications, Source};
use dr_shell::{Strings, strings::tf, t};
use dr_workspace::{Lost, Rescued, Subscription, Workspace, WsEvent};
use futures::StreamExt as _;
use gpui::{App, Global, SharedString, Task};

/// The library listened to, and until when.
struct Watch {
    root: PathBuf,
    _events: Subscription,
    _told: Task<()>,
}

impl Global for Watch {}

/// Listens to `ws`, and tells what it saved before anyone listened.
pub(crate) fn watch(ws: &Workspace, cx: &mut App) {
    let root = ws.library().paths().root.clone();
    if cx.try_global::<Watch>().is_some_and(|w| w.root == root) {
        return;
    }
    let (tx, mut rx) = futures::channel::mpsc::unbounded();
    let again = tx.clone();
    let events = ws.subscribe(move |event| {
        if matches!(event, WsEvent::Rescued(_)) {
            let _ = tx.unbounded_send(());
        }
    });
    let _ = again.unbounded_send(());
    // The App lets go of the library without waiting for this.
    let ws = ws.downgrade();
    let told = cx.spawn(async move |cx| {
        while rx.next().await.is_some() {
            let Some((rescued, lost)) = ws.upgrade().map(|ws| (ws.take_rescued(), ws.take_lost()))
            else {
                return;
            };
            cx.update(|cx| tell(rescued, lost, cx));
        }
    });
    cx.set_global(Watch {
        root,
        _events: events,
        _told: told,
    });
}

fn tell(rescued: Vec<Rescued>, lost: Vec<Lost>, cx: &mut App) {
    let named = |title: String, cx: &App| match title.trim() {
        "" => t(cx, keys::common::UNTITLED),
        _ => SharedString::from(title),
    };
    let mut told: BTreeMap<(String, Option<String>), Vec<String>> = BTreeMap::new();
    for r in rescued {
        told.entry((r.from, r.home))
            .or_default()
            .push(named(r.title, cx).to_string());
    }
    for ((from, home), titles) in told {
        let (from, titles) = (named(from, cx), Strings::get(cx).list(&titles));
        let text = match home {
            Some(home) => tf(
                cx,
                keys::notifications::rescued::UNDER,
                &[
                    ("from", &from),
                    ("home", &named(home, cx)),
                    ("titles", &titles),
                ],
            ),
            None => tf(
                cx,
                keys::notifications::rescued::OUTERMOST,
                &[("from", &from), ("titles", &titles)],
            ),
        };
        Notifications::post(Source::Sync, text, cx);
    }
    if !lost.is_empty() {
        let titles: Vec<String> = lost
            .into_iter()
            .map(|l| named(l.title, cx).to_string())
            .collect();
        let text = tf(
            cx,
            keys::notifications::rescued::LOST,
            &[("titles", &Strings::get(cx).list(&titles))],
        );
        Notifications::post(Source::Sync, text, cx);
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use dr_workspace::{Actor, WorkspaceOptions};
    use serde_json::{Value, json};

    use super::*;

    fn open(dir: &Path) -> Workspace {
        let library = dr_store::Library::open(dir, dr_testkit::seed::library_options("test"));
        Workspace::open(library.unwrap(), WorkspaceOptions::default()).unwrap()
    }

    fn call(ws: &Workspace, name: &str, input: Value) -> Value {
        ws.call(&Actor::User, name, input).unwrap()["output"].clone()
    }

    /// Everything of `from` the other side lacks, as sync brings it.
    fn bring(from: &Workspace, to: &Workspace) {
        for doc in from.library().docs(None, None).unwrap() {
            let Ok(copy) = from.library().load_copy(&doc.doc_id) else {
                continue;
            };
            let bytes = copy.export(loro::ExportMode::all_updates()).unwrap();
            match dr_workspace::sync::apply_remote_updates(
                Some(to),
                to.library(),
                &doc,
                vec![bytes],
            ) {
                Ok(_) | Err(dr_store::StoreError::Purged(_)) => {}
                Err(e) => panic!("{}: {e}", doc.doc_id),
            }
        }
    }

    fn shell(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            dr_shell::init(
                dr_shell::ShellInfo {
                    app_name: dr_platform::Identity::current().product_name,
                    bundle_id: dr_platform::Identity::current().bundle_id,
                    version: "test",
                    url_scheme: "drifting-next-dev",
                    forced_appearance: None,
                },
                dr_shell::Services::default(),
                dr_shell::SettingsFile::in_memory(),
                cx,
            );
        });
    }

    /// What the author is told on the device of `ws`.
    fn told(ws: &Workspace, cx: &mut gpui::TestAppContext) -> Vec<SharedString> {
        cx.update(|cx| watch(ws, cx));
        cx.run_until_parked();
        cx.update(|cx| {
            let items = Notifications::items(cx).iter();
            items.map(|n| n.text.clone()).collect()
        })
    }

    /// Two devices of one account that have the same book: 卷乙 in 书稿 with
    /// 第一章, 第二章 and 上半 (a level), and 番外 beside it.
    struct Pair {
        a: Workspace,
        b: Workspace,
        engines: Vec<dr_sync::SyncEngine>,
        book: Value,
        part: Value,
        volume: Value,
        half: Value,
        first: Value,
        second: Value,
        extra: Value,
        _server: dr_sync::FakeSyncServer,
        _dir: tempfile::TempDir,
    }

    const TOKEN: &str = "synthetic-token";

    impl Pair {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let a = open(&dir.path().join("a"));
            let b = open(&dir.path().join("b"));
            let server = dr_sync::FakeSyncServer::start(TOKEN);
            let engines = [&a, &b]
                .map(|ws| {
                    let runtime = std::sync::Arc::new(dr_sync::SyncRuntime::start(
                        dr_sync::SyncScheduleConfig::default(),
                    ));
                    let target = dr_sync::attach_workspace_target(ws, &runtime);
                    target.engine(server.base_url()).unwrap()
                })
                .into();
            let book = call(&a, "project.create", json!({"name": "雾港"}))["id"].clone();
            let part = json!(dr_testkit::seed::acceptance::novel_root(
                &a,
                &book.as_str().unwrap(),
                "tpl-manuscript"
            ));
            let make = |parent: &Value, title: &str, level: bool| {
                let mut input =
                    json!({"book": book, "parent": parent, "title": title, "level": level});
                if !level {
                    input["template"] = json!("tpl-chapter");
                    input["bodies"] = json!({"mod-prose": format!("{title}的正文。")});
                }
                call(&a, "entry.create", input)["id"].clone()
            };
            let volume = make(&part, "卷乙", true);
            let mut pair = Pair {
                half: make(&volume, "上半", true),
                first: make(&volume, "第一章", false),
                second: make(&volume, "第二章", false),
                extra: make(&part, "番外", false),
                a,
                b,
                engines,
                book,
                part,
                volume,
                _server: server,
                _dir: dir,
            };
            pair.sync();
            pair
        }

        /// `a`, `b`, then both again: nothing is left to bring.
        fn sync(&mut self) {
            for _ in 0..2 {
                for (ws, engine) in [&self.a, &self.b].into_iter().zip(&mut self.engines) {
                    engine.sync_once(ws.library(), TOKEN).unwrap();
                }
            }
        }

        fn at(&self, id: &Value) -> Value {
            json!({"book": self.book, "id": id})
        }

        /// `a` deletes the volume, with what is in it, for good.
        fn purge(&self, id: &Value) {
            call(&self.a, "entry.trash", self.at(id));
            call(&self.a, "entry.purge", self.at(id));
        }

        fn shift(&self, id: &Value, parent: &Value, index: usize) {
            call(
                &self.b,
                "entry.move",
                json!({"book": self.book, "id": id, "parent": parent, "index": index}),
            );
        }

        /// Writes in a chapter's body, as the author would.
        fn write(&self, ws: &Workspace, id: &Value, text: &str) {
            let doc = format!("body:{}/mod-prose", id.as_str().unwrap());
            call(
                ws,
                "prose.replace",
                json!({"doc": doc, "find": "的正文", "replace": format!("{text}的正文")}),
            );
        }

        fn text(&self, ws: &Workspace, id: &Value) -> String {
            let doc = format!("body:{}/mod-prose", id.as_str().unwrap());
            call(ws, "prose.read", json!({"doc": doc})).to_string()
        }

        /// Every stored entry of the book, in Recently Deleted too, with where
        /// it lives: the same on both devices. None is a shell whose body
        /// was deleted for good.
        fn entries(&self) -> BTreeMap<String, Option<String>> {
            let id = dr_model::id::BookId::parse(self.book.as_str().unwrap()).unwrap();
            let [a, b] = [&self.a, &self.b].map(|ws| {
                let doc = ws.library().load_copy(&format!("book:{id}")).unwrap();
                let book = dr_doc::v3::BorrowedBookV3::new(&doc, &id).unwrap();
                let entries = book.view().entries_raw();
                let purged = ws.library().purged_docs(Some(id.as_str())).unwrap();
                for e in &entries {
                    let body = format!("body:{}/", e.id);
                    let shell = purged.iter().any(|doc| doc.doc_id.starts_with(&body));
                    assert!(!shell, "nobody can write in {}", e.title);
                }
                entries
                    .into_iter()
                    .map(|e| (e.title, e.parent.map(|p| p.to_string())))
                    .collect()
            });
            assert_eq!(a, b);
            a
        }

        fn close(self) {
            self.a.close();
            self.b.close();
        }
    }

    /// SYN-006: `a` deletes the volume for good, the chapters' bodies with
    /// it, while `b` only puts them in another order, or into another level
    /// of the volume. They came back as chapters nobody could write in; they
    /// go with the volume, on both devices.
    #[gpui::test]
    fn chapters_only_moved_about_in_a_volume_deleted_elsewhere_go_with_it(
        cx: &mut gpui::TestAppContext,
    ) {
        shell(cx);
        let mut pair = Pair::new();
        pair.shift(&pair.first, &pair.volume, 2);
        pair.shift(&pair.second, &pair.half, 0);
        // What was noted on them meanwhile does not break anything either.
        let (book, first, extra) = (&pair.book, &pair.first, &pair.extra);
        call(
            &pair.b,
            "comment.create",
            json!({"book": book, "target": {"kind": "entry", "id": first}, "body": "再看看"}),
        );
        call(
            &pair.b,
            "relation_row.create_pair",
            json!({"book": book, "left": first, "right": extra,
                   "new_type": {"name": "呼应", "direction": "symmetric"}}),
        );
        pair.purge(&pair.volume);
        pair.sync();
        let entries = pair.entries();
        for title in ["卷乙", "上半", "第一章", "第二章"] {
            assert!(!entries.contains_key(title), "{entries:?}");
        }
        assert_eq!(entries["番外"].as_deref(), pair.part.as_str());
        for ws in [&pair.a, &pair.b] {
            let relations = call(ws, "relation_type.list", json!({"book": pair.book}));
            assert_eq!(relations[0]["pair_count"], 0, "{relations}");
            call(ws, "comment.list", json!({"book": pair.book}));
        }
        let told = told(&pair.b, cx);
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(told[0].contains("第一章") && told[0].contains("第二章"));
        pair.close();
    }

    /// The same with words `b` wrote in one of them, and in one whose volume
    /// stays: the words go with the chapter deleted for good, and the author
    /// is told of which, once.
    #[gpui::test]
    fn words_written_in_a_chapter_deleted_elsewhere_are_told_of(cx: &mut gpui::TestAppContext) {
        shell(cx);
        let mut pair = Pair::new();
        pair.shift(&pair.first, &pair.volume, 2);
        pair.write(&pair.b, &pair.first, "火车上写的。");
        pair.write(&pair.b, &pair.extra, "也是火车上写的。");
        pair.purge(&pair.volume);
        pair.purge(&pair.extra);
        // One is open here: its body goes once it is closed.
        let body = format!("body:{}/mod-prose", pair.extra.as_str().unwrap());
        let open = pair.b.prose_session(&body).unwrap();
        pair.sync();
        drop(open);
        pair.sync();
        let entries = pair.entries();
        assert!(!entries.contains_key("第一章") && !entries.contains_key("番外"));
        let told = told(&pair.b, cx);
        let all = told.join("\n");
        for title in ["第一章", "番外"] {
            assert_eq!(all.matches(title).count(), 1, "{told:?}");
        }
        assert!(
            !all.contains("第二章"),
            "nothing was changed in it: {told:?}"
        );
        pair.close();
    }

    /// A chapter from outside put into the volume meanwhile was no part of
    /// what `a` deleted: it is still there, it can be written in, and what is
    /// noted on it works.
    #[gpui::test]
    fn a_chapter_put_into_a_volume_deleted_elsewhere_can_be_written_in(
        cx: &mut gpui::TestAppContext,
    ) {
        shell(cx);
        let mut pair = Pair::new();
        let (book, first, extra) = (&pair.book, &pair.first, &pair.extra);
        for ws in [&pair.a, &pair.b] {
            // Each device relates it to a chapter that goes.
            call(
                ws,
                "relation_row.create_pair",
                json!({"book": book, "left": extra, "right": first,
                       "new_type": {"name": "呼应", "direction": "symmetric"}}),
            );
        }
        call(
            &pair.b,
            "entry.update",
            json!({"book": book, "id": pair.volume, "overrides": {"accept": true}}),
        );
        call(
            &pair.b,
            "membership.add",
            json!({"book": book, "host": pair.volume, "member": extra}),
        );
        call(
            &pair.b,
            "comment.create",
            json!({"book": book, "target": {"kind": "entry", "id": extra}, "body": "再看看"}),
        );
        pair.shift(&pair.extra, &pair.volume, 0);
        pair.write(&pair.b, &pair.extra, "挪进去以后写的。");
        pair.purge(&pair.volume);
        pair.sync();
        let entries = pair.entries();
        assert_eq!(entries["番外"].as_deref(), pair.part.as_str());
        assert!(!entries.contains_key("第一章"));
        for (ws, text) in [(&pair.a, "甲接着写。"), (&pair.b, "乙接着写。")] {
            pair.write(ws, &pair.extra, text);
            let relations = call(ws, "relation_type.list", json!({"book": pair.book}));
            for relation in relations.as_array().unwrap() {
                assert_eq!(relation["pair_count"], 0, "{relations}");
            }
            let comments = call(ws, "comment.list", json!({"book": pair.book}));
            assert_eq!(comments.as_array().unwrap().len(), 1, "{comments}");
            let entry = call(ws, "entry.get", pair.at(&pair.extra));
            assert!(!entry.to_string().contains(pair.volume.as_str().unwrap()));
            call(
                ws,
                "entry.update",
                json!({"book": pair.book, "id": pair.extra, "title": "番外"}),
            );
        }
        pair.sync();
        for ws in [&pair.a, &pair.b] {
            let text = pair.text(ws, &pair.extra);
            for part in ["番外", "挪进去以后写的。", "甲接着写。", "乙接着写。"]
            {
                assert!(text.contains(part), "{text}");
            }
        }
        let told = told(&pair.b, cx);
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(told[0].contains("番外") && told[0].contains("书稿"));
        pair.close();
    }

    /// What was deleted for good stays so, though the other device took it
    /// out of the volume, or out of Recently Deleted, meanwhile: its body is
    /// gone.
    #[gpui::test]
    fn chapters_taken_out_of_what_is_deleted_for_good_elsewhere_go_too(
        cx: &mut gpui::TestAppContext,
    ) {
        shell(cx);
        let mut pair = Pair::new();
        call(&pair.a, "entry.trash", pair.at(&pair.extra));
        pair.sync();
        call(&pair.b, "entry.restore", pair.at(&pair.extra));
        pair.shift(&pair.extra, &pair.part, 0);
        pair.shift(&pair.first, &pair.part, 0);
        call(&pair.a, "entry.purge", pair.at(&pair.extra));
        pair.purge(&pair.volume);
        pair.sync();
        let entries = pair.entries();
        for title in ["番外", "第一章", "第二章"] {
            assert!(!entries.contains_key(title), "{entries:?}");
        }
        let told = told(&pair.b, cx);
        assert!(told.iter().any(|t| t.contains("番外")), "{told:?}");
        pair.close();
    }

    /// SYN-006: one device deletes a volume for good while the other, on a
    /// train, writes a chapter in it. The chapter stays in the book, its
    /// words with it, and the author is told where it is.
    #[gpui::test]
    fn a_chapter_written_into_a_volume_deleted_elsewhere_stays(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let a = open(&dir.path().join("a"));
        let b = open(&dir.path().join("b"));
        let book = call(&a, "project.create", json!({"name": "雾港"}))["id"].clone();
        let part =
            dr_testkit::seed::acceptance::novel_root(&a, &book.as_str().unwrap(), "tpl-manuscript");
        let volume = call(
            &a,
            "entry.create",
            json!({"book": book, "parent": part, "title": "卷乙", "level": true}),
        )["id"]
            .clone();
        bring(&a, &b);

        let chapter = call(
            &b,
            "entry.create",
            json!({"book": book, "parent": volume, "title": "火车上写的", "template": "tpl-chapter"}),
        )["id"]
            .clone();
        call(
            &b,
            "module.set_prose",
            json!({"book": book, "owner": chapter, "module": "mod-prose",
                   "paragraphs": [{"text": "窗外一直在下雨。"}]}),
        );
        let input = json!({"book": book, "id": volume});
        call(&a, "entry.trash", input.clone());
        call(&a, "entry.purge", input);
        bring(&a, &b);
        bring(&b, &a);

        shell(cx);
        for ws in [&a, &b] {
            let entries = call(ws, "entry.list", json!({"book": book, "all": true}));
            let row = entries
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["id"] == chapter)
                .expect("the chapter is in the book");
            assert_eq!(row["parent"], json!(part));
            let input = json!({"doc": format!("body:{}/mod-prose", chapter.as_str().unwrap())});
            assert!(
                call(ws, "prose.read", input)
                    .to_string()
                    .contains("窗外一直在下雨。")
            );
        }
        // The device that merged first, here the writer's, put it right.
        let told = told(&b, cx);
        assert_eq!(told.len(), 1, "{told:?}");
        for name in ["卷乙", "书稿", "火车上写的"] {
            assert!(told[0].contains(name), "{told:?}");
        }
        a.close();
        b.close();
    }
}
