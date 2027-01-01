//! Renderer-owned editors are adopted per mounted page, not per document.
use dr_editor::ChapterEditor;
use dr_shell::{
    Services, Settings, SettingsFile, ShellInfo, Workspace,
    nav::{Open, Target},
    settings::registry,
    workspace::editors::PageView,
};
use dr_workspace::{Actor, Workspace as Library};
use gpui::{
    App, Context, Entity, Focusable as _, TestAppContext, VisualTestContext, WeakEntity, Window,
    div, prelude::*,
};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

fn call(lib: &Library, name: &str, input: Value) -> Value {
    lib.call(&Actor::User, name, input).unwrap()["output"].clone()
}
fn fixture() -> (tempfile::TempDir, Library, String, String) {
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
    let lib = Library::open_dir(dir.path(), "0.2.0-dev").unwrap();
    let entries = call(&lib, "entry.list", json!({"book":book,"all":true}));
    let entry = entries
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["template"] == "tpl-chapter")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let body = call(
        &lib,
        "module.read_prose",
        json!({"book":book,"owner":entry,"module":"mod-prose"}),
    );
    // Reuse the seed's prose for a document with a nonzero reading position.
    call(
        &lib,
        "module.set_prose",
        json!({"book":book,"owner":entry,"module":"mod-prose","paragraphs":(0..48).map(|_| json!({"text":body["paragraphs"][0]["text"]})).collect::<Vec<_>>()}),
    );
    call(
        &lib,
        "entry_template.put_module",
        json!({"book":book,"template":"tpl-chapter","module":{"id":"second","name":"Second","kind":"prose"}}),
    );
    call(
        &lib,
        "module.set_prose",
        json!({"book":book,"owner":entry,"module":"second","paragraphs":[{"text":body["paragraphs"][0]["text"]}]}),
    );
    (dir, lib, book, entry)
}

struct Body {
    module: String,
    editor: Option<Entity<ChapterEditor>>,
}
impl Render for Body {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().children(self.editor.clone())
    }
}
type Bodies = Rc<RefCell<Vec<WeakEntity<Body>>>>;

struct Whole {
    editor: Entity<dr_editor::BookEditor>,
    focus: gpui::FocusHandle,
}
impl Render for Whole {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("mounted-whole")
            .track_focus(&self.focus)
            .size_full()
            .min_h_0()
            .child(self.editor.clone())
    }
}

fn setup<'a>(
    cx: &'a mut TestAppContext,
    lib: &Library,
    book: &str,
    wrong_library: Option<Library>,
) -> (Entity<Workspace>, Bodies, &'a mut VisualTestContext) {
    cx.executor().allow_parking();
    let bodies = Bodies::default();
    cx.update(|cx| {
        dr_shell::pages::add_page_view(cx, |target, host, window, cx| {
            let Target::Book(from) = target else {
                return None;
            };
            let prepared =
                dr_editor::BookEditor::prepare(&host.library, &host.book_id, from.as_str())
                    .unwrap();
            let editor = cx.new(|cx| {
                dr_editor::BookEditor::with_prepared(
                    host.library.clone(),
                    prepared,
                    Default::default(),
                    window,
                    cx,
                )
            });
            let view = cx.new(|cx| {
                let focus = cx.focus_handle();
                cx.on_focus(&focus, window, |v: &mut Whole, window, cx| {
                    let prose = v.editor.read(cx).editor().clone();
                    window.defer(cx, move |window, cx| {
                        prose.focus_handle(cx).focus(window, cx);
                    });
                })
                .detach();
                Whole { editor, focus }
            });
            let focus = view.read(cx).focus.clone();
            dr_shell::v3::register_editor(
                &host,
                &view,
                |v, _| Some(PageView::Book(v.editor.clone())),
                cx,
            );
            Some(dr_shell::pages::ModulePage {
                view: view.into(),
                focus,
            })
        });
        let seen = bodies.clone();
        dr_shell::v3::add_module_view(cx, "prose", move |host, window, cx| {
            let source = dr_editor::v3::prepare_body(
                &host.page.library,
                &host.page.book_id,
                &host.entry,
                &host.module.id,
            )
            .unwrap();
            let doc = format!("body:{}/{}", host.entry, host.module.id);
            let editor = cx.new(|cx| {
                ChapterEditor::with_session(
                    host.page.library.clone(),
                    &host.page.book_id,
                    &doc,
                    source,
                    Default::default(),
                    window,
                    cx,
                )
            });
            let focus = editor.read(cx).editor().focus_handle(cx);
            let view = cx.new(|_| Body {
                module: host.module.id.clone(),
                editor: Some(editor),
            });
            let mut scope = host.page.clone();
            if let Some(wrong) = &wrong_library {
                scope.library = wrong.clone();
            }
            dr_shell::v3::register_editor(
                &scope,
                &view,
                |v, _| v.editor.clone().map(PageView::Doc),
                cx,
            );
            seen.borrow_mut().push(view.downgrade());
            dr_shell::v3::Rendered::new(view).focus(focus)
        });
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                library: Some(lib.clone()),
                book: Some(book.into()),
                ..Default::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
    });
    let (view, cx) = cx.add_window_view(Workspace::new);
    cx.update(|window, _| window.activate_window());
    wait(&view, cx, |w, _| w.book.v3().is_some());
    (view, bodies, cx)
}
fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
}
fn wait(
    view: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    done: impl Fn(&Workspace, &App) -> bool,
) {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        draw(cx);
        if view.read_with(cx, |w, cx| done(w, cx)) {
            return;
        }
        assert!(Instant::now() < until, "mounted editors did not settle");
        std::thread::sleep(Duration::from_millis(2));
    }
}
/// Scrolls the whole book to paragraph `n` (0 first) of `doc`, with the caret
/// at its start.
fn scroll_to_paragraph(
    editor: &Entity<dr_editor::BookEditor>,
    cx: &mut VisualTestContext,
    doc: &str,
    n: usize,
) {
    editor.update_in(cx, |e, window, cx| {
        let chapter = e.chapter_of(doc).unwrap();
        e.editor().clone().update(cx, |e, cx| {
            let at = e.book().chapters[chapter].doc.line_start(n);
            let item_ix = e.book().line_item(chapter, n);
            e.select(chapter, at..at, window, cx);
            e.list_state().scroll_to(gpui::ListOffset {
                item_ix,
                offset_in_item: gpui::px(0.),
            });
            cx.notify();
        });
    });
}

fn target(entry: &str, module: Option<&str>) -> Target {
    Target::Entry {
        id: entry.parse().unwrap(),
        module: module.map(|m| m.parse().unwrap()),
    }
}
fn open(
    view: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    target: &Target,
) -> Entity<ChapterEditor> {
    view.update(cx, |w, cx| w.open(target.clone(), Open::KEEP, cx));
    wait(view, cx, |w, _| w.editor_of(target).is_some());
    view.read_with(cx, |w, _| w.editor_of(target).unwrap().clone())
}

/// One entry, one page (kernel v5, T1): opened with and without a module it
/// is one tab whose bodies are mounted once; closing it releases them.
#[gpui::test]
fn one_page_per_entry_shares_its_mounted_editors_and_releases_them(cx: &mut TestAppContext) {
    let (_dir, lib, book, entry) = fixture();
    let (view, bodies, cx) = setup(cx, &lib, &book, None);
    let whole = target(&entry, None);
    let exact = target(&entry, Some("mod-prose"));
    let first = open(&view, cx, &whole);
    let first_roots: Vec<_> = bodies.borrow().clone();
    let second = open(&view, cx, &exact);
    assert_eq!(first.entity_id(), second.entity_id());
    view.read_with(cx, |w, _| assert_eq!(w.nav.tabs().len(), 1));
    assert_eq!(
        bodies.borrow().len(),
        first_roots.len(),
        "no second page mounts the bodies again"
    );
    // Getter returning None releases the shell's old editor as well.
    let root = first_roots
        .iter()
        .filter_map(WeakEntity::upgrade)
        .find(|v| v.read_with(cx, |v, _| v.module == "mod-prose"))
        .unwrap();
    root.update(cx, |v, cx| {
        v.editor = None;
        cx.notify();
    });
    wait(&view, cx, |w, _| {
        w.editor_of(&whole)
            .is_some_and(|e| e.entity_id() != first.entity_id())
    });
    drop(root);
    // Closing the one tab releases every body of the page.
    view.update(cx, |w, cx| {
        w.nav.close_active();
        cx.notify();
    });
    wait(&view, cx, |w, _| {
        !w.editors.contains_key(&whole.key()) && w.editor_of(&exact).is_none()
    });
    cx.run_until_parked();
    assert!(bodies.borrow().iter().all(|v| v.upgrade().is_none()));
}

#[gpui::test]
fn focused_module_drives_find_composer_preferences_and_immersive(cx: &mut TestAppContext) {
    let (_dir, lib, book, entry) = fixture();
    let (view, bodies, cx) = setup(cx, &lib, &book, None);
    let whole = target(&entry, None);
    open(&view, cx, &whole);
    let editors: Vec<_> = bodies
        .borrow()
        .iter()
        .filter_map(WeakEntity::upgrade)
        .map(|v| v.read_with(cx, |v, _| v.editor.clone().unwrap()))
        .collect();
    let second = editors
        .iter()
        .find(|e| e.read_with(cx, |e, _| e.doc_id().ends_with("/second")))
        .unwrap()
        .clone();
    cx.update(|window, cx| second.read(cx).editor().focus_handle(cx).focus(window, cx));
    wait(&view, cx, |w, _| {
        w.editor_of(&whole)
            .is_some_and(|e| e.entity_id() == second.entity_id())
    });
    view.update_in(cx, |w, window, cx| w.open_find(window, cx));
    assert!(view.read_with(cx, |w, _| w.find.is_some()));
    let find = view.read_with(cx, |w, _| w.find.clone().unwrap());
    assert_eq!(
        find.read_with(cx, |f, _| f.prose.entity_id()),
        second.read_with(cx, |e, _| e.editor().entity_id())
    );
    let query = second.read_with(cx, |e, cx| {
        e.plain_text(cx).chars().take(1).collect::<String>()
    });
    find.update_in(cx, |f, window, cx| f.set_query(&query, window, cx));
    assert!(find.read_with(cx, |f, _| f.status().total > 0));
    draw(cx);
    assert!(
        view.read_with(cx, |w, _| w.find.is_some()),
        "the selected module remains selected while the find field owns focus"
    );
    view.update_in(cx, |w, window, cx| w.close_find(window, cx));
    second.update_in(cx, |e, window, cx| {
        e.editor().update(cx, |p, cx| p.select(0, 0..2, window, cx))
    });
    cx.simulate_keystrokes(dr_view_review::NEW_COMMENT_KEYS);
    assert!(view.read_with(cx, |w, _| w.composer.is_some()));
    cx.simulate_keystrokes("escape");
    cx.update(|_, cx| {
        Settings::update(cx, |f| f.set(registry::FONT_SIZE, json!(23), None)).unwrap();
        Settings::update(cx, |f| f.set(registry::THEME, json!("dark"), None)).unwrap();
    });
    draw(cx);
    for editor in &editors {
        editor.read_with(cx, |e, cx| {
            assert_eq!(
                e.settings(),
                &dr_shell::workspace::editors::editor_settings(cx)
            )
        });
        cx.update(|window, cx| {
            assert_eq!(
                editor.read(cx).editor().read(cx).style().text,
                dr_shell::workspace::editors::base_style(&dr_ui::Theme::of(window, cx)).text
            );
        });
    }
    view.update(cx, |w, cx| w.set_immersive(true, cx));
    draw(cx);
    for editor in &editors {
        assert!(editor.read_with(cx, |e, _| e.immersive()));
    }
    assert!(second.read_with(cx, |e, cx| e.editor().read(cx).paragraph_focus()));
}

/// S2 (作者 2026-11-24): ⇧⌘V (Ctrl+Shift+V off macOS) through the app's own
/// keymap reaches the body and pastes only the text; ⌘V beside it still
/// brings another program's formatting. The clipboard is the test
/// platform's, the HTML reader a stand-in: nothing touches the system's.
#[gpui::test]
fn shift_paste_through_the_keymap_takes_only_the_text(cx: &mut TestAppContext) {
    let (_dir, lib, book, entry) = fixture();
    let (view, _, cx) = setup(cx, &lib, &book, None);
    let chapter = open(&view, cx, &target(&entry, Some("mod-prose")));
    let prose = chapter.read_with(cx, |c, _| c.editor().clone());
    cx.update(|window, cx| prose.focus_handle(cx).focus(window, cx));
    // A new paragraph at the end of the chapter, for each paste.
    let new_paragraph = |cx: &mut VisualTestContext| {
        prose.update_in(cx, |p, window, cx| {
            let end = p.book().chapters[0].doc.max_cursor();
            p.select(0, end..end, window, cx);
            p.press_enter(window, cx);
        });
        draw(cx);
    };
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("粗体".into()));
    cx.update(|_, cx| dr_editor::set_clipboard_html(cx, || Some("<h1><b>粗体</b></h1>".into())));
    let last = |cx: &mut VisualTestContext| {
        prose.read_with(cx, |p, _| {
            let doc = &p.book().chapters[0].doc;
            let line = doc.line(doc.visible_lines() - 1);
            (
                line.text.to_string(),
                line.block.get(gpui_prose::schema::block::HEADING).is_some(),
                line.spans.iter().any(|s| s.marks.bold()),
            )
        })
    };
    new_paragraph(cx);
    cx.simulate_keystrokes("secondary-shift-v");
    draw(cx);
    assert_eq!(last(cx), ("粗体".to_owned(), false, false));
    new_paragraph(cx);
    cx.simulate_keystrokes("secondary-v");
    draw(cx);
    assert_eq!(last(cx), ("粗体".to_owned(), true, true));
}

#[gpui::test]
fn identical_book_ids_in_another_library_cannot_register_into_this_page(cx: &mut TestAppContext) {
    let (_dir, lib, book, entry) = fixture();
    let (_other_dir, other, other_book, _) = fixture();
    assert_eq!(book, other_book);
    let (view, _, cx) = setup(cx, &lib, &book, Some(other));
    let wanted = target(&entry, Some("mod-prose"));
    view.update(cx, |w, cx| w.open(wanted.clone(), Open::KEEP, cx));
    wait(&view, cx, |w, cx| {
        w.editors
            .get(&wanted.key())
            .and_then(|p| p.v3.as_ref())
            .is_some_and(|v| !v.read(cx).sections.is_empty())
    });
    for _ in 0..3 {
        draw(cx);
        cx.run_until_parked();
    }
    assert!(view.read_with(cx, |w, _| w.editor_of(&wanted).is_none()));
}

#[gpui::test]
fn the_registered_manuscript_uses_the_shared_find_and_reading_position(cx: &mut TestAppContext) {
    let (_dir, lib, book, entry) = fixture();
    let (view, _, cx) = setup(cx, &lib, &book, None);
    let manuscript_id = view.read_with(cx, |w, _| w.book.v3().unwrap().roots[0].clone());
    let book_target = Target::Book(manuscript_id.parse().unwrap());
    view.update(cx, |w, cx| w.open(book_target.clone(), Open::KEEP, cx));
    wait(&view, cx, |w, _| w.book_editor().is_some());
    let editor = view.read_with(cx, |w, _| w.book_editor().unwrap().clone());
    let doc = format!("body:{entry}/mod-prose");
    scroll_to_paragraph(&editor, cx, &doc, 1);
    draw(cx);
    let expected = editor.read_with(cx, |e, cx| e.reading_position(cx).unwrap());
    assert!(expected.paragraph > 0 || expected.offset > 0.0);
    view.update(cx, |w, cx| w.store_layout(cx));
    let position = cx.update(|_, cx| {
        Settings::read(cx).layout(&book).unwrap()["book_positions"][manuscript_id.as_str()].clone()
    });
    assert_eq!(position["doc"], doc);
    assert_eq!(position["paragraph"], expected.paragraph);
    assert_eq!(position["offset"], json!(expected.offset));
    view.update_in(cx, |w, window, cx| w.open_find(window, cx));
    assert_eq!(
        view.read_with(cx, |w, cx| w
            .find
            .as_ref()
            .unwrap()
            .read(cx)
            .prose
            .entity_id()),
        editor.read_with(cx, |e, _| e.editor().entity_id())
    );
    view.update_in(cx, |w, window, cx| w.close_find(window, cx));
    view.update(cx, |w, cx| {
        w.nav.close_active();
        cx.notify();
    });
    wait(&view, cx, |w, _| w.book_editor().is_none());
    view.update(cx, |w, cx| w.open(book_target.clone(), Open::KEEP, cx));
    wait(&view, cx, |w, _| w.book_editor().is_some());
    let restored = view.read_with(cx, |w, cx| {
        w.book_editor()
            .unwrap()
            .read(cx)
            .reading_position(cx)
            .unwrap()
    });
    assert_eq!(restored.doc, doc);
    assert_eq!(restored.paragraph, expected.paragraph);
    assert!((restored.offset - expected.offset).abs() < 0.1);
    view.update_in(cx, |w, window, cx| w.open_find(window, cx));
    let editor = view.read_with(cx, |w, _| w.book_editor().unwrap().clone());
    let before = editor.read_with(cx, |e, _| e.editor().entity_id());
    editor.update_in(cx, |e, window, cx| e.reload(window, cx).unwrap());
    wait(&view, cx, |w, cx| {
        w.find.is_none() && w.book_editor().unwrap().read(cx).editor().entity_id() != before
    });
    for _ in 0..3 {
        draw(cx);
        cx.run_until_parked();
    }
    cx.update(|window, cx| {
        assert!(
            editor.read(cx).editor().focus_handle(cx).is_focused(window),
            "reloading while find owns the keyboard returns focus to the mounted editor"
        );
    });
    view.update_in(cx, |w, window, cx| w.open_find(window, cx));
    assert_eq!(
        view.read_with(cx, |w, cx| w
            .find
            .as_ref()
            .unwrap()
            .read(cx)
            .prose
            .entity_id()),
        editor.read_with(cx, |e, _| e.editor().entity_id())
    );
}

#[gpui::test]
fn preview_entry_switch_keeps_outgoing_page_on_desk_without_top_paper_flash(
    cx: &mut TestAppContext,
) {
    let (_dir, lib, book, first_entry) = fixture();
    let entries = call(&lib, "entry.list", json!({"book": book, "all": true}));
    let second_entry = entries
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["template"] == "tpl-chapter")
        .map(|e| e["id"].as_str().unwrap().to_owned())
        .find(|id| id != &first_entry)
        .expect("a second chapter entry");
    let (view, _bodies, cx) = setup(cx, &lib, &book, None);
    let first = target(&first_entry, None);
    let second = target(&second_entry, None);
    view.update(cx, |w, cx| {
        w.open(first.clone(), Open::PREVIEW, cx);
    });
    wait(&view, cx, |w, _| w.editors.contains_key(&first.key()));
    draw(cx);
    let t0 = Instant::now();
    dr_ui::anim::freeze(Some(t0));
    view.update(cx, |w, cx| {
        w.open(second.clone(), Open::PREVIEW, cx);
    });
    draw(cx);
    let top_flush_paper_quads = cx.update(|window, cx| {
        let page: gpui::Background = dr_ui::Theme::of(window, cx).palette.page.solid().into();
        let scale = window.scale_factor();
        let vp_h = f32::from(window.viewport_size().height) * scale;
        window
            .painted_quads()
            .iter()
            .filter(|q| {
                q.background == page
                    && q.bounds.origin.y.0 <= scale
                    && q.bounds.size.height.0 >= vp_h * 0.85
            })
            .count()
    });
    dr_ui::anim::freeze(None);
    assert_eq!(
        top_flush_paper_quads, 0,
        "preview switch must never flash a full-height top-aligned raised paper sheet"
    );
}

#[gpui::test]
fn workspace_publishes_initial_and_updated_prose_settings(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        let mut file = SettingsFile::in_memory();
        file.set(registry::FONT_SIZE, json!(19.0), None).unwrap();
        file.set(registry::LINE_HEIGHT, json!(1.6), None).unwrap();
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services::default(),
            file,
            cx,
        );
    });
    let (_view, cx) = cx.add_window_view(Workspace::new);
    cx.update(|window, _| window.activate_window());
    draw(cx);

    let initial = cx.update(|_, cx| dr_editor::prose_settings(cx));
    assert_eq!(initial.font_size, 19.0);
    assert_eq!(initial.line_height, 1.6);

    cx.update(|_, cx| {
        Settings::update(cx, |f| {
            f.set(registry::FONT_SIZE, json!(22.0), None).unwrap();
            f.set(registry::LINE_HEIGHT, json!(1.8), None).unwrap();
        });
    });
    draw(cx);

    let (published, expected) = cx.update(|_, cx| {
        (
            dr_editor::prose_settings(cx),
            dr_shell::workspace::editors::editor_settings(cx),
        )
    });
    assert_eq!(published.font_size, 22.0);
    assert_eq!(published.line_height, 1.8);
    assert_eq!(published, expected);
}

/// What another device wrote in the book, as sync brings it here.
fn bring(from: &Library, to: &Library, book: &str) {
    let doc = format!("book:{book}");
    let copy = from.library().load_copy(&doc).unwrap();
    let info = from.library().doc_info(&doc).unwrap().unwrap();
    let bytes = copy.export(loro::ExportMode::all_updates()).unwrap();
    dr_workspace::sync::apply_remote_updates(Some(to), to.library(), &info, vec![bytes]).unwrap();
}

/// Y-r2b-5: the same when an Agent on this computer moves the chapter being
/// written, or the volume it is in, to Recently Deleted.
#[gpui::test]
fn a_page_taken_by_an_agent_hands_its_keyboard_to_nobody(cx: &mut TestAppContext) {
    let (_dir, lib, book, entry) = fixture();
    let listed = call(&lib, "entry.list", json!({"book":book,"all":true}));
    let text = |e: &Value, key: &str| e[key].as_str().unwrap_or_default().to_owned();
    let all: Vec<Value> = listed.as_array().unwrap().clone();
    let written = all.iter().find(|e| e["id"] == entry.as_str()).unwrap();
    let (title, volume) = (text(written, "title"), text(written, "parent"));
    let other = all
        .iter()
        .find(|e| e["template"] == "tpl-chapter" && text(e, "parent") != volume)
        .map(|e| text(e, "id"))
        .expect("a chapter somewhere else");
    let (view, _, cx) = setup(cx, &lib, &book, None);
    let beside = open(&view, cx, &target(&other, None));
    drop(open(&view, cx, &target(&entry, None)));
    wait(&view, cx, |_, _| true);
    lib.call(
        &Actor::agent("outside", 1, "call-1"),
        "entry.trash",
        json!({"book": book, "id": volume}),
    )
    .unwrap();
    let gone = target(&entry, None);
    wait(&view, cx, |w, _| {
        w.editor_of(&gone).is_none() && w.editor_of(&target(&other, None)).is_some()
    });
    wait(&view, cx, |w, _| {
        w.book.v3().is_some_and(|b| b.entry(&entry).is_none())
    });
    let has_keys = cx.update(|window, cx| {
        let prose = beside.read(cx).editor().clone();
        prose.focus_handle(cx).is_focused(window)
    });
    assert!(!has_keys);
    cx.simulate_input("句话还在接着往下打");
    draw(cx);
    let body = call(
        &lib,
        "module.read_prose",
        json!({"book":book,"owner":other,"module":"mod-prose"}),
    );
    assert!(!body.to_string().contains("句话还在接着往下打"));
    let toast = view.read_with(cx, |w, _| w.toast.as_ref().map(|t| t.text.to_string()));
    let toast = toast.expect("the author is told");
    assert!(toast.contains(&title) && toast.contains("Agent"), "{toast}");
}

/// X-jny-6, SYN-006: the chapter being written goes to Recently Deleted on
/// another device. The author is told, and the entry whose page comes to the
/// front does not get the rest of the sentence.
#[gpui::test]
fn a_page_taken_by_another_device_hands_its_keyboard_to_nobody(cx: &mut TestAppContext) {
    use dr_shell::notifications::{Notifications, Source};
    let (_dir, lib, book, entry) = fixture();
    let there_dir = tempfile::tempdir().unwrap();
    let there = Library::open_dir(there_dir.path(), "0.2.0-dev").unwrap();
    let chapters: Vec<(String, String)> = call(&lib, "entry.list", json!({"book":book,"all":true}))
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["template"] == "tpl-chapter")
        .map(|e| {
            let text = |key: &str| e[key].as_str().unwrap().to_owned();
            (text("id"), text("title"))
        })
        .collect();
    let title = &chapters.iter().find(|(id, _)| *id == entry).unwrap().1;
    let other = &chapters.iter().find(|(id, _)| *id != entry).unwrap().0;
    let (view, _, cx) = setup(cx, &lib, &book, None);
    let beside = open(&view, cx, &target(other, None));
    let written = open(&view, cx, &target(&entry, None));
    let typed_into = |editor: &Entity<ChapterEditor>, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let prose = editor.read(cx).editor().clone();
            prose.focus_handle(cx).is_focused(window)
        })
    };
    wait(&view, cx, |_, _| true);
    assert!(typed_into(&written, cx));
    drop(written);

    bring(&lib, &there, &book);
    call(&there, "entry.trash", json!({"book": book, "id": entry}));
    bring(&there, &lib, &book);
    let gone = target(&entry, None);
    wait(&view, cx, |w, _| {
        w.editor_of(&gone).is_none() && w.editor_of(&target(other, None)).is_some()
    });
    wait(&view, cx, |w, _| {
        w.book.v3().is_some_and(|b| b.entry(&entry).is_none())
    });
    assert!(!typed_into(&beside, cx));
    cx.simulate_input("句话还在接着往下打");
    draw(cx);
    let body = call(
        &lib,
        "module.read_prose",
        json!({"book":book,"owner":other,"module":"mod-prose"}),
    );
    assert!(!body.to_string().contains("句话还在接着往下打"));
    let told = |view: &Entity<Workspace>, cx: &mut VisualTestContext| {
        let toast = view.read_with(cx, |w, _| w.toast.as_ref().map(|t| t.text.clone()));
        let bell: Vec<_> = cx.update(|_, cx| {
            let notices = Notifications::items(cx).iter();
            let sync = notices.filter(|n| n.source == Source::Sync);
            sync.map(|n| n.text.to_string()).collect()
        });
        (toast.unwrap_or_default().to_string(), bell)
    };
    let (toast, bell) = told(&view, cx);
    assert!(toast.contains(title.as_str()), "{toast}");
    assert_eq!(bell, [toast]);
    // It is a page like any other: the author's click gives it the keyboard.
    view.update(cx, |w, cx| w.open(target(other, None), Open::KEEP, cx));

    // The whole book goes while it is open: nothing here to go on writing.
    call(&there, "book.trash", json!({"book": book}));
    bring(&there, &lib, &book);
    wait(&view, cx, |w, _| w.book_id.is_empty());
    let (toast, bell) = told(&view, cx);
    assert_eq!(bell.len(), 2);
    assert_eq!(bell[0], toast);
}

/// Another device deletes a volume for good. The page of a chapter it had seen
/// there closes and the author is told; the one being written there meanwhile
/// is moved up a level and stays open, and nothing says that it went.
#[gpui::test]
fn a_chapter_saved_from_a_deleted_volume_stays_open(cx: &mut TestAppContext) {
    use dr_shell::notifications::Notifications;
    let (_dir, lib, book, entry) = fixture();
    let there_dir = tempfile::tempdir().unwrap();
    let there = Library::open_dir(there_dir.path(), "0.2.0-dev").unwrap();
    let parent = call(&lib, "entry.get", json!({"book":book,"id":entry}))["parent"].clone();
    let make = |parent: &serde_json::Value, title: &str, template: &str| {
        let input = json!({"book":book,"parent":parent,"title":title,"template":template});
        call(&lib, "entry.create", input)["id"].clone()
    };
    let volume = make(&parent, "卷乙", "tpl-group");
    let seen = make(&volume, "卷乙内一", "tpl-chapter");
    bring(&lib, &there, &book);
    let written = make(&volume, "路上写的一章", "tpl-chapter");
    let page = |id: &serde_json::Value| target(id.as_str().unwrap(), None);
    let (view, _, cx) = setup(cx, &lib, &book, None);
    open(&view, cx, &page(&seen));
    open(&view, cx, &page(&written));

    call(&there, "entry.trash", json!({"book":book,"id":volume}));
    call(&there, "entry.purge", json!({"book":book,"id":volume}));
    bring(&there, &lib, &book);
    wait(&view, cx, |w, _| {
        let entry = |id: &serde_json::Value| w.book.v3()?.entry(id.as_str()?);
        entry(&volume).is_none()
            && entry(&written).is_some_and(|e| e.parent.as_deref() == parent.as_str())
    });
    view.read_with(cx, |w, _| {
        assert!(w.editor_of(&page(&written)).is_some());
        assert!(w.editor_of(&page(&seen)).is_none());
        let said = w.toast.as_ref().map(|t| t.text.to_string());
        let said = said.unwrap_or_default();
        assert!(
            said.contains("卷乙内一") && !said.contains("路上写的一章"),
            "{said}"
        );
    });
    let bell: Vec<String> = cx.update(|_, cx| {
        let notices = Notifications::items(cx).iter();
        notices.map(|n| n.text.to_string()).collect()
    });
    assert!(
        bell.iter().all(|said| !said.contains("路上写的一章")),
        "{bell:?}"
    );
}
