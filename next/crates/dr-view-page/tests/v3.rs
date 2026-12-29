//! K4-G1: synthetic v3 module lifetime, undo isolation and chapter chrome.
use dr_shell::{
    Services, SettingsFile, ShellInfo, book::Book, pages::PageViewHost, v3::ModuleHost,
};
use dr_view_page::v3::BodyModule;
use dr_workspace::{Actor, Workspace};
use gpui::{Entity, EntityInputHandler, TestAppContext, VisualTestContext, WeakEntity, px, size};
use serde_json::{Value, json};
use std::{
    rc::Rc,
    time::{Duration, Instant},
};
struct Env {
    _dir: tempfile::TempDir,
    ws: Workspace,
    book: String,
    entry: String,
}
fn call(ws: &Workspace, name: &str, input: Value) -> Value {
    ws.call(&Actor::User, name, input).unwrap()["output"].clone()
}
fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let store = dr_store::Library::open(dir.path(), dr_workspace::library_options("test")).unwrap();
    let seed = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    let book = seed.books[0].book_id().to_string();
    seed.write_to(&store).unwrap();
    store.close().unwrap();
    let ws = Workspace::open_dir(dir.path(), "test").unwrap();
    let entries = call(&ws, "entry.list", json!({"book": book, "all": true}));
    let entry = entries
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["template"] == "tpl-chapter")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    Env {
        _dir: dir,
        ws,
        book,
        entry,
    }
}
fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}
fn wait(cx: &mut VisualTestContext, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        draw(cx);
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "module timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn init_shell(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        if cx.try_global::<dr_shell::strings::Strings>().is_none() {
            dr_shell::init(
                ShellInfo {
                    app_name: "Drifting Next",
                    bundle_id: "cc.drifting.next.dev",
                    version: "test",
                    url_scheme: "drifting-next-dev",
                    forced_appearance: Some(dr_ui::Appearance::Light),
                },
                Services::default(),
                SettingsFile::in_memory(),
                cx,
            );
        }
    });
}
fn body_host(e: &Env, module: &str) -> ModuleHost {
    let book = Rc::new(Book::load(&e.ws, &e.book).unwrap());
    let module = book
        .v3()
        .unwrap()
        .template_of(&e.entry)
        .unwrap()
        .modules
        .iter()
        .find(|m| m.id == module)
        .unwrap()
        .clone();
    ModuleHost {
        page: PageViewHost {
            workspace: WeakEntity::new_invalid(),
            library: e.ws.clone(),
            book_id: e.book.clone(),
            book,
        },
        entry: e.entry.clone(),
        module,
    }
}
fn open(cx: &mut TestAppContext, e: &Env, module: &str) -> (Entity<BodyModule>, VisualTestContext) {
    init_shell(cx);
    let host = body_host(e, module);
    let window = cx.add_window(|window, cx| BodyModule::new(host, window, cx));
    let view = window.root(cx).unwrap();
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.update(|window, _| window.activate_window());
    vcx.simulate_resize(size(px(1000.), px(900.)));
    vcx.update(|window, cx| {
        use gpui::Focusable as _;
        view.focus_handle(cx).focus(window, cx);
    });
    wait(&mut vcx, |cx| {
        view.read_with(cx, |v, _| v.editor().is_some())
    });
    (view, vcx)
}
#[gpui::test]
fn refresh_keeps_editors_and_undo_separate(cx: &mut TestAppContext) {
    let e = env();
    call(
        &e.ws,
        "entry_template.put_module",
        json!({"book":e.book,"template":"tpl-chapter","module":{"id":"second-prose","kind":"prose","name":"Second"}}),
    );
    let (first, mut a) = open(cx, &e, "mod-prose");
    let (second, mut b) = open(&mut a.cx.clone(), &e, "second-prose");
    let first_ed = first.read_with(&a, |v, _| v.editor().unwrap());
    let second_ed = second.read_with(&b, |v, _| v.editor().unwrap());
    let pa = first_ed.read_with(&a, |v, _| v.editor().clone());
    let pb = second_ed.read_with(&b, |v, _| v.editor().clone());
    let before_a = first_ed.read_with(&a, |v, cx| v.plain_text(cx));
    let before_b = second_ed.read_with(&b, |v, cx| v.plain_text(cx));
    pa.update_in(&mut a, |p, window, cx| {
        p.select(0, 0..0, window, cx);
        p.replace_text_in_range(None, "A", window, cx);
    });
    pb.update_in(&mut b, |p, window, cx| {
        p.select(0, 0..0, window, cx);
        p.replace_text_in_range(None, "B", window, cx);
    });
    call(
        &e.ws,
        "entry.update",
        json!({"book": e.book,"id": e.entry,"title":"Refreshed"}),
    );
    let book = Rc::new(Book::load(&e.ws, &e.book).unwrap());
    first.update(&mut a, |v, cx| v.refresh(book.clone(), cx));
    second.update(&mut b, |v, cx| v.refresh(book, cx));
    draw(&mut a);
    draw(&mut b);
    assert_eq!(
        first.read_with(&a, |v, _| v.editor().unwrap().entity_id()),
        first_ed.entity_id()
    );
    assert_eq!(
        second.read_with(&b, |v, _| v.editor().unwrap().entity_id()),
        second_ed.entity_id()
    );
    pa.update_in(&mut a, |p, window, cx| p.undo(window, cx));
    assert_eq!(first_ed.read_with(&a, |v, cx| v.plain_text(cx)), before_a);
    assert_eq!(
        second_ed.read_with(&b, |v, cx| v.plain_text(cx)),
        format!("B{before_b}")
    );
    pb.update_in(&mut b, |p, window, cx| p.undo(window, cx));
    assert_eq!(second_ed.read_with(&b, |v, cx| v.plain_text(cx)), before_b);
}
#[gpui::test]
fn chrome_reads_and_writes_v3_roles(cx: &mut TestAppContext) {
    let e = env();
    let (view, mut vcx) = open(cx, &e, "mod-prose");
    let doc = format!("body:{}/mod-prose", e.entry);
    let editor = view.read_with(&vcx, |v, _| v.editor().unwrap());
    wait(&mut vcx, |cx| {
        cx.update(|_, cx| dr_view_page::page_views(&doc, cx).is_some())
    });
    let page = editor.read_with(&vcx, |v, _| v.page_info().unwrap());
    assert_eq!(page.kind, dr_editor::page::PageKind::Chapter);
    assert!(page.storyline.is_some());
    assert!(dr_editor::page::set_synopsis(&e.ws, &e.book, &doc, "G1").unwrap());
    dr_editor::page::set_finished(&e.ws, &e.book, &doc, true).unwrap();
    assert_eq!(
        dr_editor::page::rename(&e.ws, &e.book, &doc, "  Title  ").unwrap(),
        Some("Title".into())
    );
    wait(&mut vcx, |cx| {
        editor.read_with(cx, |v, _| {
            v.page_info()
                .is_some_and(|p| p.title == "Title" && p.synopsis == "G1" && p.finished())
        })
    });
    let entry = call(&e.ws, "entry.get", json!({"book":e.book,"id":e.entry}));
    assert_eq!(entry["fields"]["mod-fields"]["summary"], "G1");
    assert_eq!(entry["fields"]["mod-fields"]["status"], "finished");
    assert_eq!(entry["title"], "Title");
}

#[gpui::test]
fn seeded_comment_sand_uses_its_body_module_only(cx: &mut TestAppContext) {
    let mut e = env();
    let comment = dr_editor::v3::read(&e.ws, &e.book, |v| {
        v.comments().into_iter().find(|c| {
            c.anchor.is_some()
                && c.target_module.is_some()
                && c.status == dr_model::kind::CommentStatus::Open
                && c.target
                    .as_ref()
                    .is_some_and(|t| t.kind == dr_model::kind::EntityKind::Entry)
        })
    })
    .unwrap()
    .expect("shared tiny seed has an anchored v3 comment");
    e.entry = comment.target.unwrap().id;
    let module = comment.target_module.unwrap().to_string();
    let (view, mut vcx) = open(cx, &e, &module);
    let editor = view.read_with(&vcx, |v, cx| v.editor().unwrap().read(cx).editor().clone());
    let id = comment.id.to_string();
    wait(&mut vcx, |cx| {
        editor.read_with(cx, |p, _| p.decoration_range(0, "comments", &id).is_some())
    });
    let before = editor.read_with(&vcx, |p, _| p.decoration_range(0, "comments", &id).unwrap());
    editor.update_in(&mut vcx, |p, window, cx| {
        p.select(0, 0..0, window, cx);
        p.replace_text_in_range(None, "A", window, cx);
    });
    draw(&mut vcx);
    assert_eq!(
        editor.read_with(&vcx, |p, _| p.decoration_range(0, "comments", &id)),
        Some(before.start + 1..before.end + 1)
    );
    let anchors = dr_editor::anchors::book_comment_anchors(&e.ws, &e.book).unwrap();
    let doc = format!("body:{}/{}", e.entry, module);
    assert!(anchors.get(&doc).unwrap().iter().any(|(i, _)| i == &id));
    assert!(
        !anchors
            .iter()
            .any(|(d, xs)| d != &doc && xs.iter().any(|(i, _)| i == &id))
    );
}

#[gpui::test]
fn body_keeps_slash_menu_and_selection_bar(cx: &mut TestAppContext) {
    let e = env();
    let (view, mut vcx) = open(cx, &e, "mod-prose");
    let editor = view.read_with(&vcx, |v, _| v.editor().unwrap());
    let prose = editor.read_with(&vcx, |e, _| e.editor().clone());
    let assist = editor.read_with(&vcx, |e, _| e.assist().clone());
    prose.update_in(&mut vcx, |p, window, cx| {
        gpui::Focusable::focus_handle(p, cx).focus(window, cx);
        p.select(0, 0..0, window, cx);
        p.replace_text_in_range(None, "/", window, cx);
    });
    draw(&mut vcx);
    assert!(assist.read_with(&vcx, |a, _| a.menu().is_some()));
    assist.update_in(&mut vcx, |a, window, cx| a.choose(Some(2), window, cx));
    assert_eq!(
        prose.read_with(&vcx, |p, _| p.book().chapters[0]
            .doc
            .line(0)
            .block
            .heading()),
        Some(2)
    );
    prose.update_in(&mut vcx, |p, window, cx| p.select(0, 0..2, window, cx));
    draw(&mut vcx);
    vcx.executor()
        .advance_clock(dr_editor::assist::BAR_DELAY + Duration::from_millis(20));
    draw(&mut vcx);
    assert!(assist.read_with(&vcx, |a, _| a.bar().is_some()));
}

fn head_release_case(cx: &mut TestAppContext, summary: bool, conflict: bool) {
    use gpui::Focusable as _;
    use std::cell::{Cell, RefCell};
    let e = env();
    let (_body, mut cx) = open(cx, &e, "mod-prose");
    let doc = format!("body:{}/mod-prose", e.entry);
    wait(&mut cx, |cx| {
        cx.update(|_, cx| dr_view_page::page_views(&doc, cx).is_some())
    });
    let head = cx.update(|_, cx| dr_view_page::page_views(&doc, cx).unwrap().0);
    let input = head.read_with(&cx, |h, _| {
        if summary {
            h.synopsis().clone()
        } else {
            h.title().clone()
        }
    });
    cx.update(|_, cx| cx.global_mut::<Services>().library = Some(e.ws.clone()));
    input.update_in(&mut cx, |a, w, cx| {
        a.focus_handle(cx).focus(w, cx);
        a.select_all_text(cx);
        a.replace_text_in_range(None, "accepted head draft", w, cx);
    });
    draw(&mut cx);
    if conflict {
        if summary {
            call(
                &e.ws,
                "module.set_field",
                json!({"book":e.book,"entry":e.entry,"module":"mod-fields","field":"summary","value":"external metadata"}),
            );
        } else {
            call(
                &e.ws,
                "entry.update",
                json!({"book":e.book,"id":e.entry,"title":"external metadata"}),
            );
        }
        let result = Rc::new(RefCell::new(None));
        let seen = result.clone();
        cx.update(|_, cx| {
            dr_shell::library::replace(
                cx,
                |_, _| unreachable!("conflicting head must block replacement"),
                move |r, _| *seen.borrow_mut() = Some(r),
            )
        });
        let until = Instant::now() + Duration::from_secs(15);
        while result.borrow().is_none() {
            cx.executor().advance_clock(Duration::from_millis(10));
            draw(&mut cx);
            assert!(Instant::now() < until);
        }
        assert!(result.borrow().as_ref().unwrap().is_err());
        input.update_in(&mut cx, |a, w, cx| a.focus_handle(cx).focus(w, cx));
        cx.simulate_keystrokes("escape");
        draw(&mut cx);
        assert_eq!(input.read_with(&cx, |a, _| a.text()), "accepted head draft");
        let metadata = call(&e.ws, "entry.get", json!({"book":e.book,"id":e.entry}));
        assert_eq!(
            if summary {
                &metadata["fields"]["mod-fields"]["summary"]
            } else {
                &metadata["title"]
            },
            "external metadata"
        );
        cx.update(|_, cx| assert!(!dr_shell::release::is_releasing(cx)));
    } else {
        let quit = Rc::new(Cell::new(false));
        let seen = quit.clone();
        cx.update(|_, cx| {
            dr_shell::quit::before_quit(cx, move |_| seen.set(true));
            dr_shell::quit::request(cx);
        });
        let until = Instant::now() + Duration::from_secs(15);
        while !quit.get() {
            cx.executor().advance_clock(Duration::from_millis(10));
            draw(&mut cx);
            assert!(Instant::now() < until);
        }
        let metadata = call(&e.ws, "entry.get", json!({"book":e.book,"id":e.entry}));
        assert_eq!(
            if summary {
                &metadata["fields"]["mod-fields"]["summary"]
            } else {
                &metadata["title"]
            },
            "accepted head draft"
        );
    }
    e.ws.close();
}
#[gpui::test]
fn synopsis_head_flushes_focused_input_before_quit(cx: &mut TestAppContext) {
    head_release_case(cx, true, false)
}
#[gpui::test]
fn synopsis_head_conflict_keeps_input_and_blocks_replacement(cx: &mut TestAppContext) {
    head_release_case(cx, true, true)
}

#[gpui::test]
fn body_module_expands_flat_beyond_720px_without_inner_clamp(cx: &mut TestAppContext) {
    use gpui::{
        AppContext as _, InteractiveElement as _, IntoElement, ParentElement as _, Render,
        StatefulInteractiveElement as _, Styled as _,
    };

    struct ScrollHost {
        body: Entity<BodyModule>,
    }
    impl Render for ScrollHost {
        fn render(
            &mut self,
            _window: &mut gpui::Window,
            _cx: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            gpui::div()
                .id("entry-scroll")
                .size_full()
                .overflow_y_scroll()
                .child(self.body.clone())
        }
    }

    let e = env();
    let paragraphs: Vec<Value> = (1..=60)
        .map(|i| {
            json!({
                "text": format!(
                    "第 {i} 段正文，在条目页里应当自然摊平展开，而不是被限制在固定高度的小滚动框里。"
                )
            })
        })
        .collect();
    call(
        &e.ws,
        "module.set_prose",
        json!({
            "book": e.book,
            "owner": e.entry,
            "module": "mod-prose",
            "paragraphs": paragraphs,
        }),
    );
    cx.executor().allow_parking();
    cx.update(|cx| {
        if cx.try_global::<dr_shell::strings::Strings>().is_none() {
            dr_shell::init(
                ShellInfo {
                    app_name: "Drifting Next",
                    bundle_id: "cc.drifting.next.dev",
                    version: "test",
                    url_scheme: "drifting-next-dev",
                    forced_appearance: Some(dr_ui::Appearance::Light),
                },
                Services::default(),
                SettingsFile::in_memory(),
                cx,
            );
        }
    });
    let book = Rc::new(Book::load(&e.ws, &e.book).unwrap());
    let module = book
        .v3()
        .unwrap()
        .template_of(&e.entry)
        .unwrap()
        .modules
        .iter()
        .find(|m| m.id == "mod-prose")
        .unwrap()
        .clone();
    let host = ModuleHost {
        page: PageViewHost {
            workspace: WeakEntity::new_invalid(),
            library: e.ws.clone(),
            book_id: e.book.clone(),
            book,
        },
        entry: e.entry.clone(),
        module,
    };
    let window = cx.add_window(|window, cx| ScrollHost {
        body: cx.new(|cx| BodyModule::new(host, window, cx)),
    });
    let body = window
        .root(cx)
        .unwrap()
        .read_with(cx, |h, _| h.body.clone());
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.simulate_resize(size(px(1000.), px(900.)));
    wait(&mut vcx, |cx| {
        body.read_with(cx, |v, _| v.editor().is_some())
    });
    let doc = format!("body:{}/mod-prose", e.entry);
    wait(&mut vcx, |cx| {
        cx.update(|_, cx| dr_view_page::page_views(&doc, cx).is_some())
    });
    draw(&mut vcx);
    draw(&mut vcx);
    let selector: &'static str =
        Box::leak(format!("v3-body-{}-mod-prose", e.entry).into_boxed_str());
    let bounds = vcx.debug_bounds(selector).expect("flat body module bounds");
    assert!(
        bounds.size.height > px(1500.0),
        "expected BodyModule to expand flat past viewport (900px) and old 720px clamp, got {:?}",
        bounds.size
    );
    e.ws.close();
}

#[gpui::test]
fn an_empty_non_book_body_takes_one_editable_line_and_grows(cx: &mut TestAppContext) {
    let mut e = env();
    call(
        &e.ws,
        "entry_template.put",
        json!({
            "book": e.book,
            "template": {
                "id": "custom-body-size",
                "name": "正文高度",
                "modules": [
                    {"id": "mod-description", "kind": "prose", "name": "任意名字", "pos": "a0", "config": {"in_book": false}},
                    {"id": "mod-prose", "kind": "prose", "name": "说明", "pos": "a1", "config": {"in_book": true}}
                ]
            }
        }),
    );
    e.entry = call(
        &e.ws,
        "entry.create",
        json!({"book": e.book, "template": "custom-body-size", "title": "高度合成条目"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    use gpui::{AppContext as _, ParentElement as _, Styled as _};

    struct EntryPage([Entity<BodyModule>; 2]);
    impl gpui::Render for EntryPage {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            gpui::div()
                .size_full()
                .flex()
                .flex_col()
                .children(self.0.clone().map(|body| gpui::div().child(body)))
        }
    }
    init_shell(cx);
    let (page, cx) = cx.add_window_view(|window, cx| {
        EntryPage(["mod-description", "mod-prose"].map(|module| {
            let host = body_host(&e, module);
            cx.new(|cx| BodyModule::new(host, window, cx))
        }))
    });
    cx.simulate_resize(size(px(1000.), px(900.)));
    cx.update(|window, _| window.activate_window());
    wait(cx, |cx| {
        page.read_with(cx, |page, cx| {
            page.0.iter().all(|body| body.read(cx).editor().is_some())
        })
    });
    let bounds = |cx: &mut VisualTestContext, module| {
        let selector = Box::leak(format!("v3-body-{}-{module}", e.entry).into_boxed_str());
        cx.debug_bounds(selector).expect("body drawn")
    };
    let row = bounds(cx, "mod-description");
    let before = row.size.height;
    assert!(
        before > px(0.) && before <= px(55.),
        "one line with paragraph spacing: {before:?}"
    );
    let book = bounds(cx, "mod-prose");
    assert_eq!(book.size.height, px(dr_view_page::v3::BODY_MIN));
    // The blank under its one line is a place to write.
    let prose = page.read_with(cx, |page, cx| {
        let body = page.0[1].read(cx);
        body.editor().unwrap().read(cx).editor().clone()
    });
    let low = gpui::point(book.center().x, book.bottom() - px(8.));
    cx.simulate_click(low, gpui::Modifiers::none());
    draw(cx);
    cx.update(|window, cx| {
        use gpui::Focusable as _;
        assert!(prose.focus_handle(cx).is_focused(window), "writing there");
    });
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    cx.simulate_input("第一段\n第二段");
    draw(cx);
    assert!(
        bounds(cx, "mod-description").size.height > before,
        "click and type grows the module"
    );
}

#[gpui::test]
fn custom_template_folio_chrome_color_and_secondary_prose(cx: &mut TestAppContext) {
    use dr_editor::page::PageKind;

    let mut e = env();
    call(
        &e.ws,
        "entry_template.put",
        json!({
            "book": e.book,
            "template": {
                "id": "custom-interlude",
                "name": "幕间",
                "level": false,
                "modules": [
                    {"id": "mod-prose", "kind": "prose", "name": "正文", "pos": "a0", "config": {"in_book": true}},
                    {"id": "mod-notes", "kind": "prose", "name": "附记", "pos": "a1", "config": {"in_book": true}},
                    {"id": "mod-description", "kind": "prose", "name": "说明", "pos": "a2", "config": {"in_book": false}},
                    {
                        "id": "mod-fields",
                        "kind": "fields",
                        "name": "属性",
                        "pos": "a3",
                        "config": {
                            "defs": [
                                {"id": "tint", "name": "颜色", "field_type": "text", "pos": "a0"}
                            ],
                            "color_field": "tint"
                        }
                    }
                ]
            }
        }),
    );

    let initial = Book::load(&e.ws, &e.book).unwrap();
    let v0 = initial.v3().unwrap();
    let ms_root = v0
        .entries
        .iter()
        .find(|x| x.template.as_deref() == Some("tpl-manuscript"))
        .unwrap()
        .id
        .clone();
    let ideas_root = v0
        .entries
        .iter()
        .find(|x| x.template.as_deref() == Some("tpl-ideas"))
        .unwrap()
        .id
        .clone();
    let lane_host = v0
        .entries
        .iter()
        .find(|x| v0.is_lane(&x.id))
        .unwrap()
        .id
        .clone();
    call(
        &e.ws,
        "module.set_field",
        json!({"book": e.book, "entry": lane_host, "module": "mod-fields", "field": "color", "value": "#2a6f97"}),
    );

    // 1. Custom non-built-in template inside manuscript gets Chapter folio, ordinal, and same-template Next sibling.
    let ms_custom = call(
        &e.ws,
        "entry.create",
        json!({"book": e.book, "parent": ms_root, "template": "custom-interlude", "title": "幕间一"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    e.entry = ms_custom.clone();

    let (primary_view, mut vcx1) = open(cx, &e, "mod-prose");
    let primary_doc = format!("body:{ms_custom}/mod-prose");
    wait(&mut vcx1, |cx| {
        cx.update(|_, cx| dr_view_page::page_views(&primary_doc, cx).is_some())
    });
    let info = primary_view
        .read_with(&vcx1, |v, _| v.editor().unwrap())
        .read_with(&vcx1, |v, _| v.page_info().unwrap());
    assert_eq!(info.kind, PageKind::Chapter);
    assert!(info.chrome);
    assert_eq!(info.template_name, "幕间");
    assert!(!info.has_synopsis);
    assert!(!info.has_status);

    let next_doc =
        dr_editor::page::new_chapter_after(&e.ws, &e.book, &primary_doc, "下一节").unwrap();
    let next_id = next_doc
        .strip_prefix("body:")
        .unwrap()
        .split('/')
        .next()
        .unwrap();
    assert_eq!(
        call(&e.ws, "entry.get", json!({"book": e.book, "id": next_id}))["template"],
        "custom-interlude",
        "creating next manuscript sibling preserves the entry's custom template"
    );

    // Secondary in-book prose and non-book `mod-description` do not mount duplicate folio chrome.
    let (secondary_view, vcx2) = open(&mut vcx1.cx.clone(), &e, "mod-notes");
    let secondary_doc = format!("body:{ms_custom}/mod-notes");
    let sec_info = secondary_view
        .read_with(&vcx2, |v, _| v.editor().unwrap())
        .read_with(&vcx2, |v, _| v.page_info().unwrap());
    assert!(!sec_info.chrome);
    assert!(
        vcx2.cx
            .update(|cx| dr_view_page::page_views(&secondary_doc, cx).is_none())
    );

    let (desc_view, vcx3) = open(&mut vcx1.cx.clone(), &e, "mod-description");
    let desc_doc = format!("body:{ms_custom}/mod-description");
    let desc_info = desc_view
        .read_with(&vcx3, |v, _| v.editor().unwrap())
        .read_with(&vcx3, |v, _| v.page_info().unwrap());
    assert!(!desc_info.chrome);
    assert!(
        vcx3.cx
            .update(|cx| dr_view_page::page_views(&desc_doc, cx).is_none())
    );

    // 2. Outside manuscript: `PageKind::Other`, template name folio, and entry color precedence
    //    (own color_field > active lane color > None when lane's level switch is off).
    let note_id = call(
        &e.ws,
        "entry.create",
        json!({"book": e.book, "parent": ideas_root, "template": "custom-interlude", "title": "城北剪影"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    call(
        &e.ws,
        "membership.add",
        json!({"book": e.book, "host": lane_host, "member": note_id}),
    );
    e.entry = note_id.clone();

    let (note_view, mut vcx4) = open(&mut vcx1.cx.clone(), &e, "mod-prose");
    let note_doc = format!("body:{note_id}/mod-prose");
    wait(&mut vcx4, |cx| {
        cx.update(|_, cx| dr_view_page::page_views(&note_doc, cx).is_some())
    });
    let note_ed = note_view.read_with(&vcx4, |v, _| v.editor().unwrap());
    let note_info = note_ed.read_with(&vcx4, |v, _| v.page_info().unwrap());
    assert_eq!(note_info.kind, PageKind::Chapter);
    assert!(note_info.chrome);
    assert_eq!(note_info.template_name, "幕间");
    assert!(note_info.storyline.is_some());
    assert_eq!(note_info.color.as_deref(), Some("#2a6f97"));

    call(
        &e.ws,
        "module.set_field",
        json!({"book": e.book, "entry": note_id, "module": "mod-fields", "field": "tint", "value": "#d97706"}),
    );
    wait(&mut vcx4, |cx| {
        note_ed.read_with(cx, |v, _| {
            v.page_info()
                .is_some_and(|p| p.color.as_deref() == Some("#d97706"))
        })
    });
    assert_eq!(
        Book::load(&e.ws, &e.book)
            .unwrap()
            .v3()
            .unwrap()
            .appearance(&note_id)
            .unwrap()
            .color
            .as_deref(),
        Some("#d97706")
    );

    call(
        &e.ws,
        "module.set_field",
        json!({"book": e.book, "entry": note_id, "module": "mod-fields", "field": "tint", "value": null}),
    );
    call(
        &e.ws,
        "entry.update",
        json!({"book": e.book, "id": lane_host, "overrides": {"accept": false}}),
    );
    wait(&mut vcx4, |cx| {
        note_ed.read_with(cx, |v, _| {
            v.page_info()
                .is_some_and(|p| p.storyline.is_none() && p.color.is_none())
        })
    });
    assert_eq!(
        Book::load(&e.ws, &e.book)
            .unwrap()
            .v3()
            .unwrap()
            .appearance(&note_id)
            .unwrap()
            .color,
        None
    );

    call(
        &e.ws,
        "entry.update",
        json!({"book": e.book, "id": lane_host, "overrides": {"accept": true}}),
    );
    wait(&mut vcx4, |cx| {
        note_ed.read_with(cx, |v, _| {
            v.page_info()
                .is_some_and(|p| p.storyline.is_some() && p.color.as_deref() == Some("#2a6f97"))
        })
    });
    e.ws.close();
}

/// DW: the book reads from the root, so a chapter living under 构想 is a
/// page of the book like any (the App numbers none); with the book off it
/// is an entry's page, its folio its template's name, ⁂ without actions.
#[gpui::test]
fn a_chapter_anywhere_is_a_book_page_and_none_is_with_the_book_off(cx: &mut TestAppContext) {
    use dr_editor::page::PageKind;

    let mut e = env();
    let initial = Book::load(&e.ws, &e.book).unwrap();
    let v0 = initial.v3().unwrap();
    let ideas_root = v0
        .entries
        .iter()
        .find(|x| x.template.as_deref() == Some("tpl-ideas"))
        .unwrap()
        .id
        .clone();
    let outside_ch = call(
        &e.ws,
        "entry.create",
        json!({
            "book": e.book,
            "parent": ideas_root,
            "template": "tpl-chapter",
            "title": "构想里的章",
            "bodies": {"mod-prose": "用了章节模板，住在构想下。"}
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();

    e.entry = outside_ch.clone();
    let (outside_view, mut outside_vcx) = open(cx, &e, "mod-prose");
    let outside_doc = format!("body:{outside_ch}/mod-prose");
    wait(&mut outside_vcx, |cx| {
        cx.update(|_, cx| dr_view_page::page_views(&outside_doc, cx).is_some())
    });
    let ed = outside_view.read_with(&outside_vcx, |v, _| v.editor().unwrap());
    let info = ed.read_with(&outside_vcx, |v, _| v.page_info().unwrap());
    assert_eq!(info.kind, PageKind::Chapter);
    let (head, _) = outside_vcx.update(|_, cx| dr_view_page::page_views(&outside_doc, cx).unwrap());
    let label = outside_vcx.update(|_, cx| head.read(cx).folio_label(cx).to_string());
    assert_eq!(label, info.template_name, "no number in the folio");
    assert!(outside_vcx.update(|_, cx| head.read(cx).has_book(cx)));

    // Turn `成书` off (`has_book: false`).
    call(
        &e.ws,
        "project.update",
        json!({"book": e.book, "has_book": false}),
    );
    let bookless_snap = Rc::new(Book::load(&e.ws, &e.book).unwrap());
    outside_view.update(&mut outside_vcx, |v, cx| v.refresh(bookless_snap, cx));
    draw(&mut outside_vcx);

    assert!(!outside_vcx.update(|_, cx| head.read(cx).has_book(cx)));
    let bookless_label = outside_vcx.update(|_, cx| head.read(cx).folio_label(cx).to_string());
    assert_eq!(bookless_label, info.template_name);
    wait(&mut outside_vcx, |cx| {
        ed.read_with(cx, |v, _| {
            v.page_info().is_some_and(|p| p.kind == PageKind::Other)
        })
    });
    e.ws.close();
}

#[gpui::test]
fn stats_pages_and_export_dialog_agree_on_the_book_read_from_the_root(cx: &mut TestAppContext) {
    use dr_editor::page::PageKind;
    use dr_view_export::{ExportDialog, Request};
    use dr_view_stats::{
        model::Live,
        v3::{self as stats_v3, Scope},
    };

    let e = env();
    cx.executor().allow_parking();
    let initial = Book::load(&e.ws, &e.book).unwrap();
    let v0 = initial.v3().unwrap();
    let ideas_root = v0
        .entries
        .iter()
        .find(|x| x.template.as_deref() == Some("tpl-ideas"))
        .unwrap()
        .id
        .clone();
    let ch1 = v0.manuscript[0].entry.clone();
    let ch2 = v0.manuscript[1].entry.clone();

    let outside_ch = call(
        &e.ws,
        "entry.create",
        json!({
            "book": e.book,
            "parent": ideas_root,
            "template": "tpl-chapter",
            "title": "构想里的章",
            "bodies": {"mod-prose": "用了章节模板，住在构想下，也在成书里。"}
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let note = call(
        &e.ws,
        "entry.create",
        json!({
            "book": e.book,
            "parent": ideas_root,
            "template": "tpl-idea",
            "title": "海图手记",
            "bodies": {"mod-prose": "构想的正文不进成书。"}
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let storylines_root = v0
        .entries
        .iter()
        .find(|x| x.template.as_deref() == Some("tpl-storylines"))
        .unwrap()
        .id
        .clone();
    let lane_a = call(
        &e.ws,
        "entry.create",
        json!({
            "book": e.book,
            "parent": storylines_root,
            "template": "tpl-storyline",
            "title": "自定泳道甲"
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let lane_b = call(
        &e.ws,
        "entry.create",
        json!({
            "book": e.book,
            "parent": storylines_root,
            "template": "tpl-storyline",
            "title": "自定泳道乙"
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    for id in [&note, &ch1] {
        call(
            &e.ws,
            "membership.add",
            json!({"book": e.book, "host": lane_a, "member": id}),
        );
    }
    call(
        &e.ws,
        "membership.add",
        json!({"book": e.book, "host": lane_b, "member": ch2}),
    );
    let view_id = dr_model::id::TimelineViewId::new_v7().to_string();
    call(
        &e.ws,
        "timeline_view.put",
        json!({
            "book": e.book,
            "view": {
                "id": view_id,
                "name": "自定视图",
                // The view binds 「故事线」, where both lanes live
                // (2026-12-04 作者定：视图绑一个层级).
                "level": storylines_root,
                "placements": [
                    {"entry": ch2, "at": 10.0},
                    {"entry": note, "at": 20.0},
                    {"entry": ch1, "at": 30.0}
                ],
                "pins": []
            }
        }),
    );
    e.ws.library().rebuild_stale_indexes().unwrap();

    // Open live editors for `[ch1, ch2, note, outside_ch]` so each change
    // also proves live `ChapterEditor` pages follow.
    let mut editors = std::collections::BTreeMap::new();
    for id in [&ch1, &ch2, &note, &outside_ch] {
        let mut sub = Env {
            _dir: tempfile::tempdir().unwrap(),
            ws: e.ws.clone(),
            book: e.book.clone(),
            entry: id.clone(),
        };
        let (view, mut vcx) = open(cx, &sub, "mod-prose");
        let doc = format!("body:{id}/mod-prose");
        wait(&mut vcx, |cx| {
            cx.update(|_, cx| dr_view_page::page_views(&doc, cx).is_some())
        });
        sub.entry.clear();
        editors.insert(id.clone(), (view, vcx));
    }

    let mut check = |cx: &mut TestAppContext| -> Vec<String> {
        let stats = stats_v3::load(&e.ws, &e.book, Scope::Book).unwrap();
        let stats_ids: Vec<String> = stats
            .manuscript
            .iter()
            .map(|d| d.entry.clone().unwrap())
            .collect();
        assert!(stats_ids.contains(&outside_ch));
        assert!(!stats_ids.contains(&note));
        assert!(stats.book_words(&Live::default()).unwrap().words > 0);
        for (id, (view, vcx)) in editors.iter_mut() {
            let want = if stats_ids.contains(id) {
                PageKind::Chapter
            } else {
                PageKind::Other
            };
            let ed = view.read_with(vcx, |v, _| v.editor().unwrap());
            wait(vcx, |cx| {
                ed.read_with(cx, |v, _| v.page_info().is_some_and(|p| p.kind == want))
            });
        }

        let (dialog, vcx) = cx.add_window_view(|window, cx| {
            ExportDialog::new(
                Some(e.ws.clone()),
                e.book.clone(),
                Request::Manuscript,
                dr_i18n::Locale::ZhCn,
                dr_i18n::Platform::Mac,
                window,
                cx,
            )
        });
        wait(vcx, |cx| {
            dialog.read_with(cx, |d, _| {
                d.manuscript().is_some_and(|m| m.outline.is_some())
            })
        });
        let export_ids = dialog.read_with(vcx, |d, _| d.manuscript().unwrap().chapters());
        assert_eq!(export_ids, stats_ids);
        stats_ids
    };

    // From the root: 书稿's chapters, then the chapter under 构想.
    let book = check(cx);
    assert_eq!(book.last(), Some(&outside_ch));
    // 构想 before 书稿: its chapter first.
    call(
        &e.ws,
        "entry.move",
        json!({"book": e.book, "id": ideas_root, "parent": null, "index": 0}),
    );
    let book = check(cx);
    assert_eq!(book.first(), Some(&outside_ch));
    e.ws.close();
}

/// UP (kernel-v5 §15 item 50, P1 甲): on an entry page the body draws no
/// head of its own. The page's head has the title and its fields the
/// synopsis; the body drew a folio line, the synopsis again and two rules.
/// Its head views are still made (the bridge and the folio read them).
#[gpui::test]
fn a_body_on_an_entry_page_draws_no_head_of_its_own(cx: &mut TestAppContext) {
    let e = env();
    let (_view, mut vcx) = open(cx, &e, "mod-prose");
    let doc = format!("body:{}/mod-prose", e.entry);
    wait(&mut vcx, |cx| {
        cx.update(|_, cx| dr_view_page::page_views(&doc, cx).is_some())
    });
    draw(&mut vcx);
    let drawn: &'static str = Box::leak(format!("page-head-{doc}").into_boxed_str());
    assert!(
        vcx.debug_bounds(drawn).is_none(),
        "the body drew its own head on the entry page"
    );
}

/// SYN-015, SYN-021: a chapter whose words are still in the cloud says so
/// instead of standing there as a blank page, takes no typing, and opens
/// when they come. Its words are not counted as none.
#[gpui::test]
fn a_body_still_in_the_cloud_is_no_blank_page(cx: &mut TestAppContext) {
    use dr_workspace::sync::{AWAITED_KEY, Awaited, SYNC_STATE_SCOPE};
    let e = env();
    let bring = |to: &Workspace, from: &Workspace, id: &str| {
        let from = from.library();
        let copy = from.load_copy(id).unwrap();
        dr_workspace::sync::apply_remote_updates(
            Some(to),
            to.library(),
            &from.doc_info(id).unwrap().unwrap(),
            vec![copy.export(loro::ExportMode::all_updates()).unwrap()],
        )
        .unwrap();
    };
    // Another device writes a chapter; the book came down, the words not yet.
    let there_dir = tempfile::tempdir().unwrap();
    let there = Workspace::open_dir(there_dir.path(), "test").unwrap();
    let book_doc = format!("book:{}", e.book);
    bring(&there, &e.ws, &book_doc);
    let made = call(
        &there,
        "entry.create",
        json!({"book": e.book, "template": "tpl-chapter", "title": "云上的一章",
               "bodies": {"mod-prose": "写在另一台电脑上。"}}),
    );
    let entry = made["id"].as_str().unwrap().to_owned();
    bring(&e.ws, &there, &book_doc);
    let doc = format!("body:{entry}/mod-prose");
    let row = |state: Awaited| {
        let key = format!("{AWAITED_KEY}{doc}");
        e.ws.library()
            .local_set(SYNC_STATE_SCOPE, &key, state.as_str(), Some(&e.book))
            .unwrap();
    };
    row(Awaited::Coming);
    let counted = |ws: &Workspace| {
        let scope = dr_view_stats::v3::Scope::Book;
        let today = dr_model::Day::parse("2026-12-28").unwrap();
        let stats = dr_view_stats::v3::load_at(ws, &e.book, scope, &today).unwrap();
        let docs = stats.manuscript.iter().chain(&stats.documents);
        docs.filter(|d| d.id == doc).all(|d| d.metrics.is_some())
    };
    assert!(!counted(&e.ws));

    init_shell(cx);
    let here = Env {
        _dir: tempfile::tempdir().unwrap(),
        ws: e.ws.clone(),
        book: e.book.clone(),
        entry: entry.clone(),
    };
    let host = body_host(&here, "mod-prose");
    let window = cx.add_window(|window, cx| BodyModule::new(host, window, cx));
    let view = window.root(cx).unwrap();
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    let shows = |cx: &mut VisualTestContext| cx.debug_bounds("v3-body-awaited").is_some();
    wait(&mut vcx, shows);
    assert!(view.read_with(&vcx, |v, _| v.editor().is_none()));
    assert!(
        e.ws.library().head(&doc).unwrap().is_none(),
        "nothing begun"
    );
    // It came damaged: still said.
    row(Awaited::Failed);
    draw(&mut vcx);
    assert!(shows(&mut vcx));

    bring(&e.ws, &there, &doc);
    wait(&mut vcx, |cx| {
        view.read_with(cx, |v, _| v.editor().is_some())
    });
    draw(&mut vcx);
    assert!(!shows(&mut vcx));
    let read = call(&e.ws, "prose.read", json!({"doc": doc})).to_string();
    assert!(read.contains("写在另一台电脑上。"), "{read}");
    assert!(counted(&e.ws));
}
