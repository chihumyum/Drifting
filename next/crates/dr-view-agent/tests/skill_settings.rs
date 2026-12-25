//! Settings → 智能 → Skill (`docs/rust-rewrite/skills.md` §5, §7): the page
//! over a real library. Importing (a new Skill, the same name twice, a
//! folder that is not a Skill), deleting and undoing it, the switch of the
//! open book, and the open Skill's name that another Skill has. Every Skill
//! is synthetic, written by the test.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use dr_model::id::BookId;
use dr_shell::{Services, SettingsFile, ShellInfo};
use dr_testkit::seed::{self, Preset};
use dr_view_agent::skill_settings::{Note, SkillsView};
use dr_workspace::commands::v3::skill::SkillRefusalReason;
use dr_workspace::{Actor, Workspace};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

struct Fixture {
    dir: tempfile::TempDir,
    ws: Workspace,
    book: BookId,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let ws = Workspace::open_dir(dir.path().join("library"), "skill-settings-test").unwrap();
        ws.set_auto_links(false);
        let seeded = seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED).unwrap();
        let book = seeded.books[0].book_id().clone();
        seeded.write_to(ws.library()).unwrap();
        Self { dir, ws, book }
    }

    /// A Skill folder `folder` whose SKILL.md says `name` and `description`.
    fn folder(&self, folder: &str, name: &str, description: &str) -> PathBuf {
        let path = self.dir.path().join("sources").join(folder);
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(
            path.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: {description}\n---\n# {name}\n\n少用排比。\n"),
        )
        .unwrap();
        path
    }

    fn call(&self, name: &str, input: Value) -> Value {
        self.ws.call(&Actor::User, name, input).unwrap()["output"].clone()
    }
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    f: &Fixture,
    book: bool,
) -> (Entity<SkillsView>, &'a mut VisualTestContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        let mut settings = SettingsFile::in_memory();
        settings
            .set(
                dr_shell::settings::registry::UI_LOCALE,
                json!("zh-CN"),
                None,
            )
            .unwrap();
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "skill-settings-test",
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                library: Some(f.ws.clone()),
                book: book.then(|| f.book.to_string()),
                ..Services::default()
            },
            settings,
            cx,
        );
    });
    let lib = f.ws.clone();
    let (view, cx) = cx.add_window_view(move |_, cx| SkillsView::new(lib, cx));
    cx.update(|window, _| window.activate_window());
    (view, cx)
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
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        draw(cx);
        // The page waits for typing to pause before it saves.
        cx.executor().advance_clock(Duration::from_millis(100));
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "Skill page condition timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn names(view: &Entity<SkillsView>, cx: &VisualTestContext) -> Vec<String> {
    view.read_with(cx, |v, _| {
        v.list()
            .unwrap_or_default()
            .iter()
            .map(|s| s.name.clone())
            .collect()
    })
}

fn note(view: &Entity<SkillsView>, cx: &VisualTestContext) -> Option<Note> {
    view.read_with(cx, |v, _| v.note().cloned())
}

/// Where `selector` was drawn (selectors with an id in them live on).
fn bounds(cx: &mut VisualTestContext, selector: &str) -> Option<gpui::Bounds<gpui::Pixels>> {
    cx.debug_bounds(Box::leak(selector.to_owned().into_boxed_str()))
}

/// The pointer over `selector` (a row shows its actions).
fn hover(cx: &mut VisualTestContext, selector: &str) {
    let bounds = bounds(cx, selector).unwrap_or_else(|| panic!("{selector} is drawn"));
    cx.simulate_mouse_move(bounds.center(), None, Modifiers::none());
    draw(cx);
}

fn click(cx: &mut VisualTestContext, selector: &str) {
    let bounds = bounds(cx, selector).unwrap_or_else(|| panic!("{selector} is drawn"));
    cx.simulate_mouse_move(bounds.center(), None, Modifiers::none());
    draw(cx);
    cx.simulate_click(bounds.center(), Modifiers::none());
    draw(cx);
}

fn import(view: &Entity<SkillsView>, path: &Path, cx: &mut VisualTestContext) {
    let path = path.to_owned();
    view.update(cx, |v, cx| v.import_path(path, None, cx));
}

#[gpui::test]
fn importing_answers_in_place_and_a_deleted_skill_comes_back(cx: &mut TestAppContext) {
    let f = Fixture::new();
    let (view, cx) = open(cx, &f, true);
    wait(cx, |cx| view.read_with(cx, |v, _| v.list().is_some()));
    assert!(names(&view, cx).is_empty());

    // A new Skill: at the top, on in this book.
    import(&view, &f.folder("ai", "去 AI 味", "改稿时删掉套话。"), cx);
    wait(cx, |cx| names(&view, cx) == ["去 AI 味"]);
    import(&view, &f.folder("talk", "对话节奏", "检查对话。"), cx);
    wait(cx, |cx| names(&view, cx) == ["对话节奏", "去 AI 味"]);
    let first = view.read_with(cx, |v, _| v.list().unwrap()[0].clone());
    assert_eq!(first.on, Some(true));
    assert!(bounds(cx, &format!("skill-on-{}", first.id)).is_some());

    // A folder that is not a Skill: the sentence under 「导入…」, and 「好」.
    let empty = f.dir.path().join("sources").join("my-notes");
    std::fs::create_dir_all(&empty).unwrap();
    std::fs::write(empty.join("notes.md"), "随手记。\n").unwrap();
    import(&view, &empty, cx);
    wait(cx, |cx| note(&view, cx).is_some());
    assert_eq!(
        note(&view, cx),
        Some(Note::Refused {
            reason: SkillRefusalReason::NoSkillMd,
            source: "my-notes".into()
        })
    );
    assert!(cx.debug_bounds("skill-note-refused").is_some());
    click(cx, "skill-note-ok");
    assert_eq!(note(&view, cx), None);

    // The same name again: asked under that Skill; 「都留着」 keeps both.
    let again = f.folder("talk-2", "对话节奏", "检查对话；新加：方言只点到为止。");
    import(&view, &again, cx);
    wait(cx, |cx| note(&view, cx).is_some());
    assert!(
        matches!(note(&view, cx), Some(Note::SameName { existing, .. }) if existing == first.id)
    );
    assert!(cx.debug_bounds("skill-note-same-name").is_some());
    click(cx, "skill-note-keep-both");
    wait(cx, |cx| {
        names(&view, cx) == ["对话节奏 2", "对话节奏", "去 AI 味"]
    });
    assert_eq!(note(&view, cx), None);

    // Once more: 「替换」 puts the new one in its place.
    let newer = f.folder("talk-3", "对话节奏", "检查对话；只看节奏。");
    import(&view, &newer, cx);
    wait(cx, |cx| note(&view, cx).is_some());
    click(cx, "skill-note-replace");
    wait(cx, |cx| {
        view.read_with(cx, |v, _| {
            v.list().is_some_and(|list| {
                list.iter()
                    .any(|s| s.id == first.id && s.description == "检查对话；只看节奏。")
            })
        })
    });
    assert_eq!(names(&view, cx).len(), 3);
    assert_eq!(note(&view, cx), None);

    // Off in this book: the switch writes the book.
    click(cx, &format!("skill-on-{}", first.id));
    wait(cx, |_| {
        f.call("skill.list", json!({"book": f.book.to_string()}))
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["id"] == first.id.as_str() && s["on"] == false)
    });

    // Deleted at once, its place says so; 「撤销」 brings it back as it was.
    hover(cx, &format!("skill-row-{}", first.id));
    click(cx, &format!("skill-delete-{}", first.id));
    wait(cx, |cx| names(&view, cx) == ["对话节奏 2", "去 AI 味"]);
    assert!(matches!(note(&view, cx), Some(Note::Removed { at: 1, .. })));
    assert!(cx.debug_bounds("skill-note-removed").is_some());
    wait(cx, |_| {
        f.call("skill.list", json!({})).as_array().unwrap().len() == 2
    });
    click(cx, "skill-note-undo");
    wait(cx, |cx| {
        names(&view, cx) == ["对话节奏 2", "对话节奏", "去 AI 味"]
    });
    assert_eq!(note(&view, cx), None);
    let back = f.call("skill.list", json!({"book": f.book.to_string()}));
    assert_eq!(back[1]["on"], false, "its switch came back too");
}

#[gpui::test]
fn the_open_skill_saves_as_it_is_edited_but_not_a_name_another_skill_has(cx: &mut TestAppContext) {
    let f = Fixture::new();
    let (view, cx) = open(cx, &f, false);
    import(&view, &f.folder("ai", "去 AI 味", "改稿时删掉套话。"), cx);
    wait(cx, |cx| names(&view, cx).len() == 1);
    import(&view, &f.folder("talk", "对话节奏", "检查对话。"), cx);
    wait(cx, |cx| names(&view, cx) == ["对话节奏", "去 AI 味"]);
    // No book in this window: no switch column.
    let id = view.read_with(cx, |v, _| v.list().unwrap()[0].id.clone());
    assert!(bounds(cx, &format!("skill-on-{id}")).is_none());

    click(cx, &format!("skill-open-{id}"));
    wait(cx, |cx| view.read_with(cx, |v, _| v.open_skill().is_some()));
    assert!(cx.debug_bounds("skill-body-box").is_some());

    // The name of the other Skill: said under the field, not saved.
    click(cx, "skill-name");
    cx.simulate_keystrokes("secondary-a");
    cx.simulate_input("去 AI 味");
    wait(cx, |cx| cx.debug_bounds("skill-name-taken").is_some());
    assert_eq!(
        f.call("skill.get", json!({"skill": id}))["value"]["name"],
        "对话节奏"
    );

    // A name of its own is saved, as is the body.
    cx.simulate_keystrokes("secondary-a");
    cx.simulate_input("对话的节奏");
    click(cx, "skill-body-box");
    cx.simulate_input("一人说话一段。");
    wait(cx, |cx| {
        let got = f.call("skill.get", json!({"skill": id}));
        got["value"]["name"] == "对话的节奏"
            && got["value"]["body"]
                .as_str()
                .is_some_and(|b| b.contains("一人说话一段。"))
            && cx.debug_bounds("skill-name-taken").is_none()
    });
}

/// On a phone the opened Skill is a page over the settings: its three words
/// one under another at a finger's size, 「导出」 and 「删除」 under them, and
/// the way back saves it and shows the list again.
#[gpui::test]
fn on_a_phone_a_skill_opens_as_a_page_over_the_list(cx: &mut TestAppContext) {
    use dr_ui::touch;
    use gpui::{px, size};
    let f = Fixture::new();
    let path = f.folder("talk", "对话节奏", "检查对话。");
    f.call("skill.import", json!({"path": path}));
    let (_, _) = open(cx, &f, true);
    cx.update(|cx| {
        dr_view_agent::skill_settings::init(cx);
        dr_ui::theme::set_reduce_motion(Some(true), cx);
        touch::set_phone(true, cx);
    });
    let (_shell, cx) = cx.add_window_view(dr_shell::Workspace::new);
    cx.simulate_resize(size(px(393.0), px(852.0)));
    cx.update(|window, cx| {
        window.activate_window();
        dr_shell::settings::open_section(dr_shell::settings::registry::Section::Skill, window, cx);
    });
    let id = f.call("skill.list", json!({}))[0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let row = format!("skill-open-{id}");
    wait(cx, |cx| bounds(cx, &row).is_some());
    assert!(bounds(cx, &format!("skill-delete-{id}")).is_none());
    click(cx, &row);
    wait(cx, |cx| cx.debug_bounds("skill-page").is_some());
    let page = cx.debug_bounds("skill-page").unwrap();
    assert_eq!((page.right(), page.bottom()), (px(393.0), px(852.0)));
    assert!(cx.debug_bounds("skill-back").is_none(), "one way back");
    for selector in ["skill-name", "skill-description", "skill-body-box"] {
        let at = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is drawn"));
        assert!(at.size.height >= px(44.0), "{selector} {at:?}");
        assert!(
            at.left() >= px(0.0) && at.right() <= px(393.0),
            "{selector} {at:?}"
        );
    }
    click(cx, "skill-name");
    cx.simulate_keystrokes("secondary-a");
    cx.simulate_input("对话的节奏");
    click(cx, "skill-page-back");
    wait(cx, |cx| cx.debug_bounds("skill-page").is_none());
    assert!(cx.debug_bounds("settings-skill-page").is_some());
    wait(cx, |_| {
        f.call("skill.list", json!({}))[0]["name"] == "对话的节奏"
    });

    // 「删除」 on its page: gone, and the list says so where it was.
    wait(cx, |cx| bounds(cx, &row).is_some());
    click(cx, &row);
    wait(cx, |cx| cx.debug_bounds("skill-detail-delete").is_some());
    click(cx, "skill-detail-delete");
    wait(cx, |cx| cx.debug_bounds("skill-page").is_none());
    assert!(cx.debug_bounds("skill-note-removed").is_some());
}
