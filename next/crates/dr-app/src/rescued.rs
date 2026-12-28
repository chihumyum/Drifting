//! Tells the author when a merge saved entries another device was putting
//! into an entry that was deleted for good
//! ([`dr_workspace::Workspace::take_rescued`]): where they are now.

use std::collections::BTreeMap;
use std::path::PathBuf;

use dr_i18n::keys;
use dr_shell::notifications::{Notifications, Source};
use dr_shell::{strings::tf, t};
use dr_workspace::{Rescued, Subscription, Workspace, WsEvent};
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
            let Some(rescued) = ws.upgrade().map(|ws| ws.take_rescued()) else {
                return;
            };
            cx.update(|cx| tell(rescued, cx));
        }
    });
    cx.set_global(Watch {
        root,
        _events: events,
        _told: told,
    });
}

fn tell(rescued: Vec<Rescued>, cx: &mut App) {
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
        let (from, titles) = (named(from, cx), titles.join("、"));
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
        cx.update(|cx| watch(&b, cx));
        cx.run_until_parked();
        let told: Vec<_> = cx.update(|cx| {
            let items = Notifications::items(cx).iter();
            items.map(|n| n.text.clone()).collect()
        });
        assert_eq!(told.len(), 1, "{told:?}");
        for name in ["卷乙", "书稿", "火车上写的"] {
            assert!(told[0].contains(name), "{told:?}");
        }
        a.close();
        b.close();
    }
}
