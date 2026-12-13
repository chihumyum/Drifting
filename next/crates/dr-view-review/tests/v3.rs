use dr_doc::prose::ProseDoc;
use dr_model::{
    DocId, Origin,
    id::{BodyDocId, CommentId, ModuleId},
    kind::{CommentOrigin, CommentStatus, EntityKind},
    shared::EntityRef,
    v3::ModuleSpec,
};
use dr_view_review::{
    Filter,
    v3::{self, Place, Target},
};
use dr_workspace::{Actor, Workspace};
use serde_json::{Value, json};

struct Fixture {
    _dir: tempfile::TempDir,
    ws: Workspace,
    book: String,
    entry: String,
    first: String,
    second: String,
    floating: String,
    missing: String,
    quote: String,
}

fn call(ws: &Workspace, name: &str, input: Value) -> Value {
    ws.call(&Actor::User, name, input).unwrap()["output"].clone()
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let store =
        dr_store::Library::open(dir.path(), dr_workspace::library_options("0.2.0-dev")).unwrap();
    let mut seed = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    let b = &mut seed.books[0];
    let original = b
        .book
        .view()
        .comments()
        .into_iter()
        .find(|c| c.anchor.is_some())
        .unwrap();
    let entry = original.target.as_ref().unwrap().id.clone();
    let source = b
        .prose
        .iter()
        .find(|p| p.doc_id() == &v3::prose_doc(&original).unwrap())
        .unwrap();
    let text = source.view().text_in(0..source.view().len() - 1).unwrap();
    let module = ModuleId::parse("second-body").unwrap();
    let mut prose = ProseDoc::create(
        DocId::Body(BodyDocId::new(entry.parse().unwrap(), module.clone())),
        12345,
    )
    .unwrap();
    prose
        .edit(Origin::User, |t| t.insert_paragraphs(0, &text))
        .0
        .unwrap();
    let quote = prose.view().text_in(0..4).unwrap();
    let anchor = prose.view().anchor(0..4).unwrap();
    let template = b
        .book
        .view()
        .entry(&entry.parse().unwrap())
        .unwrap()
        .template
        .unwrap();
    let second = CommentId::new_v7();
    let floating = CommentId::new_v7();
    let missing = CommentId::new_v7();
    b.book
        .edit(Origin::User, |t| {
            t.template(&template)?.put_module(&ModuleSpec::prose(
                module.clone(),
                "Second body",
                true,
                false,
            ))?;
            t.comment(&second)?
                .target(original.target.as_ref())?
                .module(Some(&module))?
                .linked_body(&original.body)?
                .origin(&CommentOrigin::Marker)?
                .status(&CommentStatus::Resolved)?
                .anchor(Some(&anchor))?
                .quote(Some(&quote))?;
            t.comment(&floating)?
                .linked_body(&original.body)?
                .origin(&CommentOrigin::Marker)?;
            t.comment(&missing)?
                .target(original.target.as_ref())?
                .module(Some(&ModuleId::parse("missing-body").unwrap()))?
                .linked_body(&original.body)?
                .anchor(Some(&anchor))?
                .quote(Some(&quote))?;
            Ok(())
        })
        .0
        .unwrap();
    b.prose.push(prose);
    let book = b.book_id().to_string();
    seed.write_to(&store).unwrap();
    store.close().unwrap();
    let ws = Workspace::open_dir(dir.path(), "0.2.0-dev").unwrap();
    Fixture {
        _dir: dir,
        ws,
        book,
        entry,
        first: original.id.to_string(),
        second: second.to_string(),
        floating: floating.to_string(),
        missing: missing.to_string(),
        quote,
    }
}

fn ids(list: &v3::Listing) -> Vec<String> {
    list.open
        .iter()
        .chain(&list.resolved)
        .flat_map(|g| &g.items)
        .map(|i| i.comment.id.to_string())
        .collect()
}

#[test]
fn sources_and_current_scope_keep_entry_and_module_identity() {
    let f = fixture();
    let before = f.ws.observe(&format!("book:{}", f.book)).unwrap().version;
    let snapshot = v3::load(&f.ws, &f.book).unwrap();
    let first = Target::Entry {
        id: f.entry.clone(),
        module: Some("mod-prose".into()),
    };
    let second = Target::Entry {
        id: f.entry.clone(),
        module: Some("second-body".into()),
    };
    let first_items = ids(&snapshot.listing(Filter::All, Some(&first)));
    assert!(first_items.contains(&f.first));
    assert!(!first_items.contains(&f.second));
    assert_eq!(
        ids(&snapshot.listing(Filter::All, Some(&second))).as_slice(),
        std::slice::from_ref(&f.second)
    );
    assert!(
        snapshot
            .listing(Filter::Comments, Some(&second))
            .resolved
            .is_empty()
    );
    let all = ids(&snapshot.listing(
        Filter::All,
        Some(&Target::Entry {
            id: f.entry.clone(),
            module: None,
        }),
    ));
    assert!(all.contains(&f.first) && all.contains(&f.second) && all.contains(&f.missing));
    let entry_only = Target::Entry {
        id: f.entry.clone(),
        module: None,
    };
    let item = snapshot
        .items
        .iter()
        .find(|i| i.comment.id.as_str() == f.second)
        .unwrap();
    assert_eq!(item.place, Place::On(entry_only.clone()));
    assert_eq!(item.target, Some(second));
    assert_eq!(item.module_name.as_deref(), Some("Second body"));
    assert!(!item.retained);
    let missing_item = snapshot
        .items
        .iter()
        .find(|i| i.comment.id.as_str() == f.missing)
        .unwrap();
    assert_eq!(missing_item.place, Place::On(entry_only.clone()));
    assert!(missing_item.target_missing);
    assert_eq!(missing_item.target, Some(entry_only));
    assert_eq!(
        f.ws.observe(&format!("book:{}", f.book)).unwrap().version,
        before
    );
    f.ws.shutdown().unwrap();
}

#[test]
fn current_review_is_scoped_to_the_comment_target() {
    let f = fixture();
    let scope = Target::Entry {
        id: f.entry.clone(),
        module: Some("second-body".into()),
    };
    let snapshot = v3::load(&f.ws, &f.book).unwrap();
    let listed = ids(&snapshot.listing(Filter::All, Some(&scope)));
    assert!(listed.contains(&f.second));
    assert!(!listed.contains(&f.floating));
    assert!(ids(&snapshot.listing(Filter::All, None)).contains(&f.floating));
    f.ws.shutdown().unwrap();
}

#[test]
fn trash_and_removed_modules_preserve_comments_and_exact_originals() {
    let f = fixture();
    let original = v3::original(&f.ws, &f.book, &f.second).unwrap().unwrap();
    assert_eq!(original.text, f.quote);
    assert_eq!(original.changed, Some(false));
    let before_docs = f.ws.library().docs(Some(&f.book), None).unwrap().len();
    assert_eq!(
        v3::original(&f.ws, &f.book, &f.missing)
            .unwrap()
            .unwrap()
            .changed,
        Some(true)
    );
    assert_eq!(
        f.ws.library().docs(Some(&f.book), None).unwrap().len(),
        before_docs
    );
    call(
        &f.ws,
        "entry_template.remove_module",
        json!({"book":f.book,"template":"tpl-chapter","module":"second-body"}),
    );
    let snapshot = v3::load(&f.ws, &f.book).unwrap();
    let item = snapshot
        .items
        .iter()
        .find(|i| i.comment.id.as_str() == f.second)
        .unwrap();
    assert!(item.retained);
    assert!(
        matches!(item.place, Place::On(Target::Entry { ref id, ref module }) if id == &f.entry && module.is_none())
    );
    assert_eq!(
        item.target,
        Some(Target::Entry {
            id: f.entry.clone(),
            module: Some("second-body".into()),
        })
    );
    assert_eq!(
        v3::original(&f.ws, &f.book, &f.second).unwrap(),
        Some(original.clone())
    );
    let parent = call(&f.ws, "entry.get", json!({"book":f.book,"id":f.entry}))["parent"].clone();
    assert!(parent.is_string());
    call(&f.ws, "entry.trash", json!({"book":f.book,"id":parent}));
    let snapshot = v3::load(&f.ws, &f.book).unwrap();
    assert_eq!(
        snapshot
            .items
            .iter()
            .find(|i| i.comment.id.as_str() == f.second)
            .unwrap()
            .place,
        Place::Gone
    );
    assert_eq!(
        v3::original(&f.ws, &f.book, &f.second).unwrap(),
        Some(original)
    );
    call(&f.ws, "entry.restore", json!({"book":f.book,"id":parent}));
    assert!(matches!(
        v3::load(&f.ws, &f.book)
            .unwrap()
            .items
            .iter()
            .find(|i| i.comment.id.as_str() == f.second)
            .unwrap()
            .place,
        Place::On(_)
    ));
    let old = dr_testkit::seed::acceptance::empty_source(f.ws.library());
    assert!(v3::load(&f.ws, &old).is_err());
    assert!(
        f.ws.call(&Actor::User, "comment.list", json!({"book":old}))
            .is_err()
    );
    f.ws.shutdown().unwrap();
}

#[test]
fn material_and_unscoped_sources_never_choose_an_entry_body() {
    let seed = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    let book = &seed.books[0].book;
    let mut comment = book.view().comments().remove(0);
    comment.target = Some(EntityRef::new(EntityKind::Material, "retired-material"));
    comment.target_module = None;
    assert_eq!(v3::prose_doc(&comment), None);
    comment.target = Some(EntityRef::new(EntityKind::Entry, "entry"));
    assert_eq!(v3::prose_doc(&comment), None, "no default module guessed");
    comment.target = None;
    assert_eq!(v3::prose_doc(&comment), None);
}

#[gpui::test]
fn panel_follows_module_scope_jumps_directly_and_refreshes_entry_changes(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::{Context, IntoElement, ParentElement, Render, Styled, Window, div};
    use std::{
        cell::RefCell,
        rc::Rc,
        time::{Duration, Instant},
    };
    struct Root {
        book: String,
        target: Target,
        opened: Rc<RefCell<Vec<Target>>>,
    }
    impl Render for Root {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let opened = self.opened.clone();
            div().size_full().child(dr_view_review::v3_panel::panel(
                "v3-review-test",
                &self.book,
                Some(self.target.clone()),
                dr_i18n::Locale::En,
                dr_i18n::Platform::Mac,
                Rc::new(move |t, _, _| opened.borrow_mut().push(t)),
                Rc::new(|_| Some(dr_ui::sand::Kind::Element)),
                cx,
            ))
        }
    }
    fn wait(
        cx: &mut gpui::VisualTestContext,
        mut done: impl FnMut(&mut gpui::VisualTestContext) -> bool,
    ) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            cx.executor().advance_clock(Duration::from_millis(30));
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            if done(cx) {
                break;
            }
            assert!(Instant::now() < deadline, "v3 review did not load");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    let f = fixture();
    cx.executor().allow_parking();
    cx.update(|cx| dr_view_review::init(Some(f.ws.clone()), cx));
    let target = Target::Entry {
        id: f.entry.clone(),
        module: Some("second-body".into()),
    };
    let opened = Rc::new(RefCell::new(Vec::new()));
    let (root, cx) = cx.add_window_view(|_, _| Root {
        book: f.book.clone(),
        target: target.clone(),
        opened: opened.clone(),
    });
    let view = cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        dr_view_review::view("v3-review-test", cx).unwrap()
    });
    wait(cx, |cx| {
        view.read_with(cx, |v, _| v.listing().resolved_count > 0)
    });
    view.update(cx, |v, cx| v.set_current_only(true, cx));
    assert_eq!(
        view.read_with(cx, |v, _| v.listing().resolved[0].items[0].id.clone()),
        f.second
    );
    let title = view.read_with(cx, |v, _| v.source_summary(&f.second).unwrap().0);
    assert!(title.contains("Second body"));
    cx.update(|window, cx| view.update(cx, |v, cx| v.jump(&f.second, window, cx)));
    assert_eq!(opened.borrow().as_slice(), &[target]);
    root.update(cx, |r, cx| {
        r.target = Target::Entry {
            id: f.entry.clone(),
            module: Some("mod-prose".into()),
        };
        cx.notify();
    });
    wait(cx, |cx| {
        view.read_with(cx, |v, _| {
            let list = v.listing();
            let ids: Vec<_> = list
                .open
                .iter()
                .chain(&list.resolved)
                .flat_map(|g| &g.items)
                .map(|i| i.id.as_str())
                .collect();
            ids.contains(&f.first.as_str()) && !ids.contains(&f.second.as_str())
        })
    });
    call(&f.ws, "entry.trash", json!({"book":f.book,"id":f.entry}));
    wait(cx, |cx| {
        view.read_with(cx, |v, _| {
            v.listing()
                .open
                .iter()
                .chain(&v.listing().resolved)
                .any(|g| {
                    g.place == dr_view_review::Place::Gone
                        && g.items.iter().any(|i| i.id == f.first)
                })
        })
    });
    let count = opened.borrow().len();
    cx.update(|window, cx| view.update(cx, |v, cx| v.jump(&f.first, window, cx)));
    assert_eq!(
        opened.borrow().len(),
        count,
        "a hidden source cannot be opened"
    );
    cx.update(|_, cx| dr_view_review::release(cx));
    assert!(
        cx.update(|_, cx| dr_view_review::view("v3-review-test", cx))
            .is_none()
    );
    f.ws.close();
}

/// `kernel-v5.md` §16: while the author's 「自动要素链接」 is off, a comment's
/// automatic links read as text and those picked with @ stay links; the
/// Review tab follows the setting at once, and the comment is not rewritten.
#[gpui::test]
fn the_review_tab_follows_the_authors_setting_at_once(cx: &mut gpui::TestAppContext) {
    use gpui::{Context, IntoElement, ParentElement, Render, Styled, Window, div};
    use std::{
        rc::Rc,
        time::{Duration, Instant},
    };
    struct Root {
        book: String,
    }
    impl Render for Root {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(dr_view_review::v3_panel::panel(
                "v3-review-auto-links",
                &self.book,
                None,
                dr_i18n::Locale::En,
                dr_i18n::Platform::Mac,
                Rc::new(|_, _, _| {}),
                Rc::new(|_| Some(dr_ui::sand::Kind::Element)),
                cx,
            ))
        }
    }
    let f = fixture();
    // A character linking by itself, and one picked with @ while off.
    let people = call(&f.ws, "entry.list", json!({"book":f.book,"all":true}))
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["template"] == "tpl-category")
        .unwrap()["id"]
        .clone();
    let on = call(
        &f.ws,
        "entry.create",
        json!({"book":f.book,"parent":people,"title":"白鹭洲","template":"tpl-character"}),
    )["id"]
        .clone();
    assert_eq!(
        call(&f.ws, "entry.get", json!({"book":f.book,"id":on}))["auto_link"],
        true
    );
    let off = call(
        &f.ws,
        "entry.create",
        json!({"book":f.book,"parent":people,"title":"青石巷","template":"tpl-character","auto_link":false}),
    )["id"]
        .clone();
    let made = call(
        &f.ws,
        "comment.create",
        json!({"book":f.book,"body":{"text":"白鹭洲与青石巷","links":[{"start":4,"end":7,"entry":off}]}}),
    );
    let id = made["id"].as_str().unwrap().to_owned();
    let body = |ws: &Workspace| {
        call(ws, "comment.list", json!({"book":f.book}))
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == id.as_str())
            .unwrap()["body"]
            .clone()
    };
    let stored = body(&f.ws);
    assert_eq!(
        stored["links"],
        json!([
            {"start":0,"end":3,"entry":on},
            {"start":4,"end":7,"entry":off,"manual":true},
        ])
    );

    cx.executor().allow_parking();
    cx.update(|cx| dr_view_review::init(Some(f.ws.clone()), cx));
    let (_root, cx) = cx.add_window_view(|_, _| Root {
        book: f.book.clone(),
    });
    let view = cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        dr_view_review::view("v3-review-auto-links", cx).unwrap()
    });
    let shown = |cx: &mut gpui::VisualTestContext| {
        view.read_with(cx, |v, _| {
            let list = v.listing();
            list.open
                .iter()
                .chain(&list.resolved)
                .flat_map(|g| &g.items)
                .find(|i| i.id == id)
                .map(|i| {
                    i.body
                        .links
                        .iter()
                        .map(|l| l.entry.to_string())
                        .collect::<Vec<_>>()
                })
        })
    };
    let wait_for = |cx: &mut gpui::VisualTestContext, want: Vec<String>| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            cx.executor().advance_clock(Duration::from_millis(30));
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            if shown(cx).as_ref() == Some(&want) {
                break;
            }
            assert!(Instant::now() < deadline, "{:?} != {want:?}", shown(cx));
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let both = vec![
        on.as_str().unwrap().to_owned(),
        off.as_str().unwrap().to_owned(),
    ];
    wait_for(cx, both.clone());
    // Off: what the shell does when the author turns it off.
    f.ws.set_auto_links(false);
    cx.update(|_, cx| dr_view_review::auto_links_changed(cx));
    wait_for(cx, vec![off.as_str().unwrap().to_owned()]);
    assert_eq!(body(&f.ws), stored, "nothing is rewritten");
    view.read_with(cx, |v, _| {
        let snap = v.v3_snapshot().unwrap();
        let display = snap.rich_body(&id).expect("rich_body");
        let display_links: Vec<&str> = display.blocks[0]
            .runs
            .iter()
            .filter_map(|r| r.marks.entity.as_deref())
            .collect();
        assert_eq!(display_links, vec![off.as_str().unwrap()]);
    });
    f.ws.set_auto_links(true);
    cx.update(|_, cx| dr_view_review::auto_links_changed(cx));
    wait_for(cx, both);
    cx.update(|_, cx| dr_view_review::release(cx));
    f.ws.close();
}

#[gpui::test]
fn editing_comment_with_auto_links_off_keeps_automatic_links_unpromoted(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::{Context, IntoElement, ParentElement, Render, Styled, Window, div, px, size};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    struct Root {
        book: String,
    }
    impl Render for Root {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(dr_view_review::v3_panel::panel(
                "v3-review-edit-auto-links-off",
                &self.book,
                None,
                dr_i18n::Locale::ZhCn,
                dr_i18n::Platform::Mac,
                Rc::new(|_, _, _| {}),
                Rc::new(|_| Some(dr_ui::sand::Kind::Element)),
                cx,
            ))
        }
    }

    cx.update(|cx| {
        cx.bind_keys(dr_ui::input::bindings());
        gpui_prose::bind_keys(cx);
        cx.bind_keys(dr_editor::highlight::key_bindings());
    });

    let f = fixture();
    let people = call(&f.ws, "entry.list", json!({"book":f.book,"all":true}))
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["template"] == "tpl-category")
        .unwrap()["id"]
        .clone();
    let auto_entry = call(
        &f.ws,
        "entry.create",
        json!({"book":f.book,"parent":people,"title":"白鹭洲","template":"tpl-character"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let manual_entry = call(
        &f.ws,
        "entry.create",
        json!({"book":f.book,"parent":people,"title":"青石巷","template":"tpl-character","auto_link":false}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let id = call(
        &f.ws,
        "comment.create",
        json!({"book":f.book,"body":{"text":"白鹭洲与青石巷","links":[{"start":4,"end":7,"entry":manual_entry}]}}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let read_raw = |ws: &Workspace| -> dr_model::v3::RichText {
        let book_id = dr_model::id::BookId::parse(&f.book).unwrap();
        let cid = CommentId::parse(&id).unwrap();
        ws.read_book_v3(&f.book, move |doc, _| {
            let b = dr_doc::v3::BorrowedBookV3::new(doc, &book_id)
                .map_err(|e| dr_workspace::WsError::Invalid(e.to_string()))?;
            Ok(b.view().comment_body_rich_raw(&cid).expect("raw rich body"))
        })
        .unwrap()
    };

    let initial_raw = read_raw(&f.ws);
    assert!(initial_raw.blocks[0].runs.iter().any(|r| {
        r.text == "白鹭洲"
            && r.marks.entity.as_deref() == Some(auto_entry.as_str())
            && !r.marks.entity_manual
    }));
    assert!(initial_raw.blocks[0].runs.iter().any(|r| {
        r.text == "青石巷"
            && r.marks.entity.as_deref() == Some(manual_entry.as_str())
            && r.marks.entity_manual
    }));

    cx.executor().allow_parking();
    cx.update(|cx| dr_view_review::init(Some(f.ws.clone()), cx));
    let (_root, cx) = cx.add_window_view(|_, _| Root {
        book: f.book.clone(),
    });
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1200.0), px(800.0)));
    let view = cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        dr_view_review::view("v3-review-edit-auto-links-off", cx).unwrap()
    });
    cx.update(|_, cx| {
        dr_view_review::v3_panel::set_fill_width("v3-review-edit-auto-links-off", Some(1200.0), cx);
    });

    let wait_until = |cx: &mut gpui::VisualTestContext,
                      done: &dyn Fn(&mut gpui::VisualTestContext) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            cx.executor().advance_clock(Duration::from_millis(30));
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            if done(cx) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for review state"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let snap_links = |cx: &mut gpui::VisualTestContext| -> Option<Vec<(String, bool)>> {
        view.read_with(cx, |v, _| {
            let rich = v.v3_snapshot()?.rich_body(&id)?;
            Some(
                rich.blocks[0]
                    .runs
                    .iter()
                    .filter_map(|r| {
                        r.marks
                            .entity
                            .as_ref()
                            .map(|e| (e.clone(), r.marks.entity_manual))
                    })
                    .collect(),
            )
        })
    };

    wait_until(cx, &|cx| {
        snap_links(cx)
            == Some(vec![
                (auto_entry.clone(), false),
                (manual_entry.clone(), true),
            ])
    });

    f.ws.set_auto_links(false);
    cx.update(|_, cx| dr_view_review::auto_links_changed(cx));
    wait_until(cx, &|cx| {
        snap_links(cx) == Some(vec![(manual_entry.clone(), true)])
    });

    cx.update(|window, cx| view.update(cx, |v, cx| v.open_sheet(&id, window, cx)));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let editor = view
        .read_with(cx, |v, _| v.sheet_editor())
        .expect("sheet editor");
    let seeded_links: Vec<String> = editor.read_with(cx, |ed, cx| {
        ed.rich_value(cx).blocks[0]
            .runs
            .iter()
            .filter_map(|r| r.marks.entity.clone())
            .collect()
    });
    assert_eq!(seeded_links, vec![manual_entry.clone()]);

    cx.update(|window, cx| editor.update(cx, |ed, cx| ed.focus(window, cx)));
    let prose = editor.read_with(cx, |ed, _| ed.prose_editor().clone());
    prose.update_in(cx, |p, window, cx| p.select(0, 4..7, window, cx));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.simulate_keystrokes("secondary-b");
    prose.update_in(cx, |p, window, cx| {
        let end = p.book().chapters[0].doc.max_cursor();
        p.select(0, end..end, window, cx);
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.simulate_input("，补写");
    cx.update(|window, cx| window.draw(cx).clear(cx));

    view.update(cx, |v, cx| v.flush_sheet_edit(false, cx));
    wait_until(cx, &|cx| {
        !view.read_with(cx, |v, _| v.is_writing(&id))
            && read_raw(&f.ws).plain_text() == "白鹭洲与青石巷，补写"
            && view.read_with(cx, |v, _| {
                v.v3_snapshot()
                    .and_then(|s| s.rich_body(&id))
                    .is_some_and(|r| r.plain_text() == "白鹭洲与青石巷，补写")
            })
    });

    let after_raw = read_raw(&f.ws);
    assert!(
        after_raw.blocks[0].runs.iter().any(|r| {
            r.text == "白鹭洲"
                && r.marks.entity.as_deref() == Some(auto_entry.as_str())
                && !r.marks.entity_manual
        }),
        "untouched automatic link must stay entity_manual == false: {after_raw:?}"
    );
    assert!(
        after_raw.blocks[0].runs.iter().any(|r| {
            r.text == "青石巷"
                && r.marks.entity.as_deref() == Some(manual_entry.as_str())
                && r.marks.entity_manual
                && r.marks.bold
        }),
        "manual link and bold edit must both be persisted: {after_raw:?}"
    );
    assert_eq!(snap_links(cx), Some(vec![(manual_entry.clone(), true)]));

    f.ws.set_auto_links(true);
    cx.update(|_, cx| dr_view_review::auto_links_changed(cx));
    wait_until(cx, &|cx| {
        snap_links(cx)
            == Some(vec![
                (auto_entry.clone(), false),
                (manual_entry.clone(), true),
            ])
    });
    let reloaded_editor_links: Vec<(String, bool)> = editor.read_with(cx, |ed, cx| {
        ed.rich_value(cx).blocks[0]
            .runs
            .iter()
            .filter_map(|r| {
                r.marks
                    .entity
                    .as_ref()
                    .map(|e| (e.clone(), r.marks.entity_manual))
            })
            .collect()
    });
    assert_eq!(
        reloaded_editor_links,
        vec![(auto_entry, false), (manual_entry, true)]
    );

    cx.update(|_, cx| dr_view_review::release(cx));
    f.ws.close();
}

#[test]
fn stable_create_anchors_follow_prefixes_and_partial_deletion_but_refuse_foreign_or_gone_text() {
    use dr_workspace::dto::AnchorBytes;
    let f = fixture();
    let doc = format!("body:{}/second-body", f.entry);
    let session = f.ws.prose_session(&doc).unwrap();
    let anchor = AnchorBytes::from(&session.reader().view().anchor(0..4).unwrap().encode());
    let input = json!({"book":f.book,"target":{"kind":"entry","id":f.entry},
        "module":"second-body","anchor":anchor,"body":f.quote});
    let before = f.ws.observe(&format!("book:{}", f.book)).unwrap().version;
    let mut both = input.clone();
    both["range"] = json!([0, 4]);
    assert!(f.ws.call(&Actor::User, "comment.create", both).is_err());
    let mut malformed = input.clone();
    malformed["anchor"]["start"] = json!("bad");
    assert!(
        f.ws.call(&Actor::User, "comment.create", malformed)
            .is_err()
    );
    let original_doc = format!("body:{}/mod-prose", f.entry);
    let other = f.ws.prose_session(&original_doc).unwrap();
    let mut foreign = input.clone();
    foreign["anchor"] = json!(AnchorBytes::from(
        &other.reader().view().anchor(0..4).unwrap().encode()
    ));
    assert!(f.ws.call(&Actor::User, "comment.create", foreign).is_err());
    assert_eq!(
        f.ws.observe(&format!("book:{}", f.book)).unwrap().version,
        before
    );
    let prefix = format!("{} ", f.quote);
    let offset = prefix.chars().count();
    session.edit(move |t| t.insert_text(0, &prefix)).unwrap();
    let made = call(&f.ws, "comment.create", input.clone());
    let comments = v3::load(&f.ws, &f.book).unwrap();
    let made = comments
        .items
        .iter()
        .find(|c| c.comment.id.as_str() == made["id"].as_str().unwrap())
        .unwrap();
    assert_eq!(made.comment.quote.as_deref(), Some(f.quote.as_str()));
    assert_eq!(
        made.comment.target_module.as_ref().unwrap().as_str(),
        "second-body"
    );
    session.edit(move |t| t.delete(offset..offset + 1)).unwrap();
    let partial = call(&f.ws, "comment.create", input.clone());
    let comments = v3::load(&f.ws, &f.book).unwrap();
    let partial = comments
        .items
        .iter()
        .find(|c| c.comment.id.as_str() == partial["id"].as_str().unwrap())
        .unwrap();
    let remainder: String = f.quote.chars().skip(1).collect();
    assert_eq!(partial.comment.quote.as_deref(), Some(remainder.as_str()));
    let end = session.reader().view().len() - 1;
    session.edit(move |t| t.delete(0..end)).unwrap();
    let before = f.ws.observe(&format!("book:{}", f.book)).unwrap().version;
    assert!(f.ws.call(&Actor::User, "comment.create", input).is_err());
    assert_eq!(
        f.ws.observe(&format!("book:{}", f.book)).unwrap().version,
        before
    );
    f.ws.close();
}

#[test]
fn stable_anchor_creation_checks_the_observed_source_version_before_writing() {
    use dr_workspace::{WritePreconditions, dto::AnchorBytes};
    let f = fixture();
    let doc = format!("body:{}/second-body", f.entry);
    let book_doc = format!("book:{}", f.book);
    let session = f.ws.prose_session(&doc).unwrap();
    let anchor = AnchorBytes::from(&session.reader().view().anchor(0..4).unwrap().encode());
    let input = json!({"book":f.book,"target":{"kind":"entry","id":f.entry},
        "module":"second-body","anchor":anchor,"body":f.quote});
    let observed = [
        f.ws.observe(&book_doc).unwrap(),
        f.ws.observe(&doc).unwrap(),
    ];
    let prefix = f.quote.clone();
    session.edit(move |t| t.insert_text(0, &prefix)).unwrap();
    let before = f.ws.observe(&book_doc).unwrap().version;
    let comments = call(&f.ws, "comment.list", json!({"book":f.book}));
    let mut missing = WritePreconditions::from_observations([f.ws.observe(&book_doc).unwrap()]);
    missing.require_all = false;
    assert!(matches!(
        f.ws.call_guarded(&Actor::User, "comment.create", input.clone(), missing),
        Err(dr_workspace::WsError::Conflict(_))
    ));
    let error =
        f.ws.call_guarded(
            &Actor::User,
            "comment.create",
            input.clone(),
            WritePreconditions::from_observations(observed),
        )
        .unwrap_err();
    assert!(
        matches!(error, dr_workspace::WsError::Conflict(_)),
        "{error:?}"
    );
    assert_eq!(f.ws.observe(&book_doc).unwrap().version, before);
    assert_eq!(
        call(&f.ws, "comment.list", json!({"book":f.book})),
        comments
    );

    // A fresh source observation permits the same stable anchor. It still
    // quotes the selected text, not the newly inserted prefix.
    let observed = [
        f.ws.observe(&book_doc).unwrap(),
        f.ws.observe(&doc).unwrap(),
    ];
    let made =
        f.ws.call_guarded(
            &Actor::User,
            "comment.create",
            input,
            WritePreconditions::from_observations(observed),
        )
        .unwrap()["output"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
    let after = v3::load(&f.ws, &f.book).unwrap();
    assert_eq!(
        after
            .items
            .iter()
            .find(|i| i.comment.id.as_str() == made)
            .unwrap()
            .comment
            .quote
            .as_deref(),
        Some(f.quote.as_str())
    );
    f.ws.close();
}
