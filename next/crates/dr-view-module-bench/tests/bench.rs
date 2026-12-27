//! CM3's workbench in a real workspace window on GPUI's test platform
//! (`custom-modules.md` §7, §8): the pill and the side columns it brings,
//! given back when another pill comes to the front, closed, or a fill
//! covers the paper; blocks added, moved and taken away with the entry's
//! values kept; the preview's four rows; a press on the preview picking a
//! node and only the vocabulary's steps offered for it; ⌘Z and ⇧⌘Z; a
//! change made elsewhere shown at once, and a write over it refused; the
//! wheel over the desk beside its paper scrolls it (r1205 F2). The
//! modules are dr-testkit's samples (`fixtures/modules/`). On a phone the
//! workbench is one page over the workspace, the preview over the Agent.

use std::time::{Duration, Instant};

use dr_model::custom_module::{LookSize, ModuleValue, validate_module_value};
use dr_shell::{
    Services, SettingsFile, ShellInfo,
    nav::{Open, Target},
    settings::registry,
    workspace::FillPlace,
};
use dr_ui::Appearance;
use dr_view_module_bench::{Bench, Breadth, Content, LOOK_TAB};
use dr_workspace::{Actor, Workspace, WorkspaceOptions, library_options};
use gpui::{AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};

const FORESHADOWING: &str =
    include_str!("../../dr-testkit/fixtures/modules/foreshadowing.driftingmodule");

struct Env {
    _dir: tempfile::TempDir,
    ws: Workspace,
    book: String,
    entry: String,
    module: String,
}

fn call(ws: &Workspace, name: &str, input: Value) -> Value {
    ws.call(&Actor::User, name, input)
        .unwrap_or_else(|e| panic!("{name}: {e}"))["output"]
        .clone()
}

/// A book whose template `tpl-mod` draws 伏笔追踪 (`mod-c`), an entry of it
/// with one item kept, and my module.
fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let lib = dr_store::Library::open(dir.path().join("lib"), library_options("test")).unwrap();
    let ws = Workspace::open(lib, WorkspaceOptions::default()).unwrap();
    let book = call(&ws, "project.create", json!({"name": "工作台"}))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let module = call(
        &ws,
        "custom_module.create",
        json!({"value": serde_json::from_str::<Value>(FORESHADOWING).unwrap()}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    call(
        &ws,
        "entry_template.put",
        json!({"book": book, "template": {
            "id": "tpl-mod", "name": "章", "modules": [
                {"id": "mod-text", "kind": "prose", "name": "正文"},
                {"id": "mod-c", "kind": "custom", "name": "伏笔追踪", "config": {"module": module}}
            ]
        }}),
    );
    let entry = call(
        &ws,
        "entry.create",
        json!({"book": book, "title": "雾港", "template": "tpl-mod"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let item = call(
        &ws,
        "module.add_custom_item",
        json!({"book": book, "entry": entry, "module": "mod-c", "path": [], "list": "items"}),
    )["item"]
        .as_str()
        .unwrap()
        .to_owned();
    call(
        &ws,
        "module.set_custom_value",
        json!({"book": book, "entry": entry, "module": "mod-c",
               "path": [{"list": "items", "item": item}], "block": "line", "value": "墙上的旧照片"}),
    );
    Env {
        _dir: dir,
        ws,
        book,
        entry,
        module,
    }
}

fn mine(e: &Env) -> ModuleValue {
    let v = call(&e.ws, "custom_module.get", json!({"id": e.module}))["value"].clone();
    serde_json::from_value(v).unwrap()
}

/// The book's copy of my module, as the entry's template draws it.
fn copy_of(e: &Env) -> ModuleValue {
    let r = call(
        &e.ws,
        "module.read_custom",
        json!({"book": e.book, "entry": e.entry, "module": "mod-c"}),
    );
    serde_json::from_value(r["value"].clone()).unwrap()
}

/// The Agent replaces my module with `value` (`custom_module.update` as the
/// Agent: its settlement receipt is written with it).
fn agent_writes(e: &Env, turn: u32, value: &ModuleValue) {
    e.ws.call(
        &Actor::agent("cw-session", turn, format!("call-{turn}")),
        "custom_module.update",
        json!({"id": e.module, "value": serde_json::to_value(value).unwrap()}),
    )
    .unwrap();
}

/// Waits until the book's copy is `want` (the copy follows my module).
fn copy_becomes(e: &Env, cx: &mut VisualTestContext, want: &ModuleValue) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while copy_of(e) != *want {
        assert!(Instant::now() < deadline, "the book's copy follows");
        draw(cx);
    }
}

fn undo_in_bench(bench: &Entity<Bench>, cx: &mut VisualTestContext, redo: bool) {
    cx.update(|window, cx| {
        let focus = bench.read(cx).focus.clone();
        focus.focus(window, cx);
    });
    if redo {
        cx.dispatch_action(dr_shell::actions::Redo);
    } else {
        cx.dispatch_action(dr_shell::actions::Undo);
    }
    settle(bench, cx);
}

fn line_value(e: &Env) -> Value {
    let r = call(
        &e.ws,
        "module.read_custom",
        json!({"book": e.book, "entry": e.entry, "module": "mod-c"}),
    );
    r["values"]["items"]["value"][0]["values"]["line"]["value"].clone()
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

fn bounds(cx: &mut VisualTestContext, selector: &str) -> Option<gpui::Bounds<gpui::Pixels>> {
    let selector: &'static str = Box::leak(selector.to_owned().into_boxed_str());
    cx.debug_bounds(selector)
}

fn shown(cx: &mut VisualTestContext, selector: &str) -> bool {
    bounds(cx, selector).is_some()
}

fn click(cx: &mut VisualTestContext, selector: &str) {
    draw(cx);
    let at = bounds(cx, selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"))
        .center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    draw(cx);
    cx.simulate_click(at, Modifiers::none());
    draw(cx);
}

fn until(cx: &mut VisualTestContext, what: &str, done: impl Fn(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        draw(cx);
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn workspace<'a>(
    cx: &'a mut TestAppContext,
    e: &Env,
) -> (Entity<dr_shell::Workspace>, &'a mut VisualTestContext) {
    let (view, cx) = window(cx, e, size(px(1440.0), px(900.0)));
    // Both columns open (a new layout keeps them closed).
    view.update_in(cx, |ws, window, cx| {
        ws.toggle_left(window, cx);
        ws.toggle_right(window, cx);
    });
    draw(cx);
    (view, cx)
}

/// The app's window with the book of `e` in it.
fn window<'a>(
    cx: &'a mut TestAppContext,
    e: &Env,
    of: gpui::Size<gpui::Pixels>,
) -> (Entity<dr_shell::Workspace>, &'a mut VisualTestContext) {
    cx.executor().allow_parking();
    let lib = e.ws.clone();
    cx.update(|cx| {
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
                url_scheme: "drifting-next-dev",
                forced_appearance: Some(Appearance::Light),
            },
            Services {
                deep_links: None,
                crash_reports: None,
                library: Some(lib),
                library_failure: None,
                book: Some(e.book.clone()),
            },
            SettingsFile::in_memory(),
            cx,
        );
        dr_view_module_bench::init(cx);
        dr_shell::Settings::update(cx, |f| f.set(registry::REDUCE_MOTION, json!(true), None))
            .unwrap();
    });
    let (view, cx) = cx.add_window_view(dr_shell::Workspace::new);
    cx.simulate_resize(of);
    let deadline = Instant::now() + Duration::from_secs(10);
    while view.read_with(cx, |ws, _| ws.book.v3().is_none()) {
        assert!(Instant::now() < deadline, "the book did not open");
        draw(cx);
        std::thread::sleep(Duration::from_millis(5));
    }
    (view, cx)
}

fn module_target(e: &Env) -> Target {
    Target::Module(e.module.parse().unwrap())
}

/// Opens the workbench and waits until it has read its module.
fn open_bench(
    view: &Entity<dr_shell::Workspace>,
    e: &Env,
    cx: &mut VisualTestContext,
) -> Entity<Bench> {
    let target = module_target(e);
    view.update(cx, |ws, cx| ws.open(target, Open::KEEP, cx));
    let id = e.module.parse().unwrap();
    until(cx, "the workbench", |cx| {
        let ws = view.clone();
        cx.update(|_, cx| {
            dr_view_module_bench::bench_of(&ws, &id, cx).is_some_and(|b| b.read(cx).value.is_some())
        })
    });
    let ws = view.clone();
    let bench = cx.update(|_, cx| dr_view_module_bench::bench_of(&ws, &id, cx).unwrap());
    settle(&bench, cx);
    bench
}

fn settle(bench: &Entity<Bench>, cx: &mut VisualTestContext) {
    let b = bench.clone();
    until(cx, "the workbench to store", move |cx| {
        b.read_with(cx, |b, _| b.is_settled())
    });
}

/// The workbench is a pill of the project; while it is in front the side
/// columns are its own, and they come back when another pill is in front,
/// when its pill closes and while a fill covers the paper. Its own columns
/// do not fill.
#[gpui::test]
fn the_side_columns_follow_the_workbench_pill(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = workspace(cx, &e);
    let ours = |cx: &mut VisualTestContext| {
        shown(cx, "module-bench-left")
            && shown(cx, "right-page-tab-row")
            && shown(cx, "module-bench-look-panel")
    };
    let theirs =
        |cx: &mut VisualTestContext| shown(cx, "v3-sidebar") && !shown(cx, "module-bench-left");
    draw(cx);
    assert!(theirs(cx), "the project's columns before");
    let _bench = open_bench(&view, &e, cx);
    until(cx, "the workbench's columns", ours);
    assert!(!shown(cx, "v3-sidebar"));
    assert!(shown(cx, "module-bench"), "its paper");
    assert_eq!(
        view.read_with(cx, |ws, _| ws.page_tab()).as_deref(),
        Some(LOOK_TAB)
    );
    // Its own columns do not fill (the full moons are dimmed).
    let filled = view.update(cx, |ws, cx| {
        ws.enter_fill_with_motion(FillPlace::Left, true, cx)
    });
    assert!(!filled);
    let filled = view.update(cx, |ws, cx| {
        ws.enter_fill_with_motion(FillPlace::Right, true, cx)
    });
    assert!(!filled);
    // Another pill in front: the project's columns.
    let entry = Target::Entry {
        id: e.entry.parse().unwrap(),
        module: None,
    };
    view.update(cx, |ws, cx| ws.open(entry, Open::KEEP, cx));
    until(cx, "the project's columns", theirs);
    // Back to the workbench.
    view.update(cx, |ws, cx| {
        let i = ws
            .nav
            .tabs()
            .iter()
            .position(|t| t.key() == module_target(&e).key())
            .unwrap();
        ws.nav.activate(i);
        cx.notify();
    });
    until(cx, "the workbench's columns again", ours);
    // The bottom panel fills: the paper is covered, the columns are the
    // project's; leaving the fill brings the workbench's back.
    let filled = view.update(cx, |ws, cx| {
        ws.enter_fill_with_motion(FillPlace::Bottom, true, cx)
    });
    assert!(filled);
    until(cx, "the project's columns under a fill", |cx| {
        !shown(cx, "module-bench-left")
    });
    view.update(cx, |ws, cx| ws.exit_fill_with_motion(true, cx));
    until(cx, "the workbench's columns after the fill", ours);
    // The Agent is the right column's last tab: the same conversation.
    let target = module_target(&e);
    view.update(cx, |ws, cx| ws.show_page_tab(&target, "agent", cx));
    draw(cx);
    assert_eq!(
        view.read_with(cx, |ws, _| ws.page_tab()).as_deref(),
        Some("agent")
    );
    // Its pill closes: the project's columns.
    view.update(cx, |ws, cx| {
        ws.nav.forget(&module_target(&e));
        cx.notify();
    });
    until(cx, "the project's columns after closing", theirs);
}

/// Blocks added from 「积木」 go into the picked list; a block is renamed
/// and moved by id; one taken away takes its nodes but the entry keeps its
/// value, back with ⌘Z.
#[gpui::test]
fn blocks_change_and_entries_keep_their_values(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = workspace(cx, &e);
    let bench = open_bench(&view, &e, cx);
    until(cx, "「装什么」", |cx| {
        shown(cx, "module-bench-block-items")
    });
    // Picked 「伏笔」 (a list), a 「数字」 goes into its items.
    click(cx, "module-bench-block-items");
    assert_eq!(
        bench.read_with(cx, |b, _| b.sel_block.clone()).as_deref(),
        Some("items")
    );
    click(cx, "module-bench-add-number");
    settle(&bench, cx);
    let v = mine(&e);
    validate_module_value(&v).unwrap();
    let items = &v.block("items").unwrap().blocks;
    assert_eq!(items.len(), 4);
    let added = items.last().unwrap().id.clone();
    assert_eq!(v.scope_of(&added), Some(Some("items")));
    // Taken away: gone from my module and from what the entry shows...
    click(cx, "module-bench-block-line");
    let at = bounds(cx, "module-bench-block-line").unwrap().center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    click(cx, "module-bench-block-delete-line");
    settle(&bench, cx);
    assert!(mine(&e).block("line").is_none());
    let deadline = Instant::now() + Duration::from_secs(10);
    while line_value(&e) != Value::Null {
        assert!(Instant::now() < deadline, "the copy follows my module");
        draw(cx);
    }
    // ...and back with ⌘Z, the entry's words with it.
    cx.update(|window, cx| {
        let focus = bench.read(cx).focus.clone();
        focus.focus(window, cx);
    });
    cx.dispatch_action(dr_shell::actions::Undo);
    settle(&bench, cx);
    assert!(mine(&e).block("line").is_some());
    let deadline = Instant::now() + Duration::from_secs(10);
    while line_value(&e) != json!("墙上的旧照片") {
        assert!(
            Instant::now() < deadline,
            "the value comes back with the block"
        );
        draw(cx);
    }
    // ⇧⌘Z takes it away again; ⌘Z twice more undoes the number too.
    cx.dispatch_action(dr_shell::actions::Redo);
    settle(&bench, cx);
    assert!(mine(&e).block("line").is_none());
    cx.dispatch_action(dr_shell::actions::Undo);
    cx.dispatch_action(dr_shell::actions::Undo);
    settle(&bench, cx);
    let v = mine(&e);
    assert_eq!(v.block("items").unwrap().blocks.len(), 3);
    assert_eq!(
        v,
        serde_json::from_str::<ModuleValue>(FORESHADOWING).unwrap()
    );
}

/// The preview's four rows set what it draws; a press on a node picks it
/// and the right column shows 「长什么样」 with it, offering only the
/// vocabulary's steps, and a step chosen is stored and valid.
#[gpui::test]
fn the_preview_picks_nodes_and_the_look_sets_steps(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = workspace(cx, &e);
    let bench = open_bench(&view, &e, cx);
    until(cx, "the preview", |cx| shown(cx, "module-bench-preview"));
    let width = |cx: &mut VisualTestContext| {
        f32::from(bounds(cx, "module-bench-preview").unwrap().size.width)
    };
    let medium = width(cx);
    bench.update(cx, |b, cx| b.set_breadth(Breadth::Narrow, cx));
    draw(cx);
    let narrow = width(cx);
    bench.update(cx, |b, cx| b.set_breadth(Breadth::Wide, cx));
    draw(cx);
    let wide = width(cx);
    assert!(narrow < medium && medium < wide, "{narrow} {medium} {wide}");
    for content in [Content::Blank, Content::Real, Content::Sample] {
        bench.update(cx, |b, cx| b.set_content(content, cx));
        draw(cx);
        assert!(shown(cx, "module-bench-preview"));
    }
    bench.update(cx, |b, cx| b.set_dark(true, cx));
    draw(cx);
    assert!(shown(cx, "module-bench-preview"));
    bench.update(cx, |b, cx| b.set_dark(false, cx));
    // The borrowed entry is the book's 「雾港」.
    assert_eq!(
        bench
            .read_with(cx, |b, _| b.real.as_ref().map(|r| r.title.clone()))
            .as_deref(),
        Some("雾港")
    );
    // Show the right column's 「写给 Agent」, then press the list's first
    // item box in the preview: picked, and 「长什么样」 shows it.
    let target = module_target(&e);
    view.update(cx, |ws, cx| ws.show_page_tab(&target, "guide", cx));
    bench.update(cx, |b, cx| b.set_size(LookSize::Block, cx));
    draw(cx);
    let preview = bounds(cx, "module-bench-preview").unwrap();
    let at = preview.origin + gpui::point(px(40.0), px(56.0));
    cx.simulate_mouse_move(at, None, Modifiers::none());
    draw(cx);
    cx.simulate_click(at, Modifiers::none());
    draw(cx);
    let picked = bench.read_with(cx, |b, _| b.sel_node.clone());
    assert!(picked.is_some(), "a node is picked");
    assert_eq!(
        view.read_with(cx, |ws, _| ws.page_tab()).as_deref(),
        Some(LOOK_TAB)
    );
    // Pick the each node from the tree: its rows are the each's.
    click(cx, "module-bench-node-root");
    assert_eq!(bench.read_with(cx, |b, _| b.sel_node.clone()), Some(vec![]));
    assert!(shown(cx, "module-bench-prop-sep"));
    assert!(shown(cx, "module-bench-prop-link"));
    assert!(!shown(cx, "module-bench-prop-font"), "no type for a list");
    // Its gap, 24: stored, valid.
    bench.update(cx, |b, cx| {
        b.change(
            |v| {
                dr_view_module_bench::edit::set_prop(
                    v,
                    LookSize::Block,
                    &[],
                    dr_view_module_bench::edit::Prop::Gap(24),
                )
            },
            cx,
        )
    });
    settle(&bench, cx);
    let v = mine(&e);
    validate_module_value(&v).unwrap();
    let dr_model::custom_module::Node::Each(each) = &v.look.block else {
        panic!("the root is the list");
    };
    assert_eq!(each.gap, Some(24));
    // The item box: a box's rows, nothing outside the vocabulary.
    click(cx, "module-bench-node-0");
    for row in [
        "dir", "gap", "pad", "align", "width", "border", "bg", "radius", "deco",
    ] {
        assert!(shown(cx, &format!("module-bench-prop-{row}")), "{row}");
    }
    // 铺满 follows 一块 until laid out on its own.
    bench.update(cx, |b, cx| b.set_size(LookSize::Full, cx));
    draw(cx);
    assert!(!shown(cx, "module-bench-node-root"), "no tree of its own");
    bench.update(cx, |b, cx| {
        b.change(
            |v| dr_view_module_bench::edit::set_own(v, LookSize::Full, true),
            cx,
        )
    });
    settle(&bench, cx);
    draw(cx);
    assert!(shown(cx, "module-bench-node-root"));
    assert!(mine(&e).look.full.is_some());
}

/// My module changed elsewhere (the Agent, another device): the workbench
/// shows it at once; a change made here over one it had not seen is not
/// written, and the author hears so.
#[gpui::test]
fn a_change_made_elsewhere_shows_and_is_never_written_over(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = workspace(cx, &e);
    let bench = open_bench(&view, &e, cx);
    let mut other = mine(&e);
    other.name = "伏笔（别处改的）".into();
    call(
        &e.ws,
        "custom_module.update",
        json!({"id": e.module, "value": serde_json::to_value(&other).unwrap()}),
    );
    let b = bench.clone();
    until(cx, "the change made elsewhere", move |cx| {
        b.read_with(cx, |b, _| b.name() == Some("伏笔（别处改的）"))
    });
    // The pill's name follows.
    let target = module_target(&e);
    let title = cx.update(|_, cx| dr_shell::workspace::title_of(&view.read(cx).book, &target, cx));
    assert_eq!(title.as_ref(), "伏笔（别处改的）");
    // Changed again elsewhere, and here before the workbench read it.
    let mut third = other.clone();
    third.name = "伏笔（第三处）".into();
    call(
        &e.ws,
        "custom_module.update",
        json!({"id": e.module, "value": serde_json::to_value(&third).unwrap()}),
    );
    bench.update(cx, |b, cx| {
        b.change(
            |v| dr_view_module_bench::edit::rename(v, "伏笔（这里改的）"),
            cx,
        )
    });
    settle(&bench, cx);
    assert_eq!(mine(&e).name, "伏笔（第三处）", "not written over");
    assert_eq!(
        bench
            .read_with(cx, |b, _| b.name().map(str::to_owned))
            .as_deref(),
        Some("伏笔（第三处）")
    );
    assert!(
        view.read_with(cx, |ws, _| ws.toast.is_some()),
        "the author hears it was not saved"
    );
}

/// CW 1, the workbench open: the Agent's change to my module goes on top
/// of the steps made here; ⌘Z takes it back (the whole module, the book's
/// copy with it), the author's own steps are still under it, and ⇧⌘Z
/// brings the Agent's change back.
#[gpui::test]
fn the_agents_change_while_the_workbench_is_open_is_a_step_of_undo(cx: &mut TestAppContext) {
    let e = env();
    let original = mine(&e);
    let (view, cx) = workspace(cx, &e);
    let bench = open_bench(&view, &e, cx);
    // A step of the author's here: a number into 「伏笔」.
    bench.update(cx, |b, cx| b.pick_block("items", cx));
    bench.update(cx, |b, cx| {
        b.add_block(dr_model::custom_module::BlockKind::Number, cx)
    });
    settle(&bench, cx);
    let authors = mine(&e);
    assert_ne!(authors, original);
    copy_becomes(&e, cx, &authors);
    // The Agent renames it and takes a block away, while it is open.
    let mut agents = dr_view_module_bench::edit::rename(&authors, "伏笔（Agent 改的）").unwrap();
    agents = dr_view_module_bench::edit::remove_block(&agents, "line").unwrap();
    agent_writes(&e, 1, &agents);
    let (b, want) = (bench.clone(), agents.clone());
    until(cx, "the Agent's change shown", move |cx| {
        b.read_with(cx, |b, _| b.value.as_ref() == Some(&want) && b.is_settled())
    });
    assert!(bench.read_with(cx, |b, _| b.can_undo()));
    assert!(!bench.read_with(cx, |b, _| b.can_redo()));
    assert_eq!(
        bench.read_with(cx, |b, _| b.undo_top().cloned()),
        Some(authors.clone()),
        "the step back is what the Agent changed"
    );
    // ⌘Z: the Agent's change taken back, whole; the book's copy follows.
    undo_in_bench(&bench, cx, false);
    assert_eq!(mine(&e), authors);
    copy_becomes(&e, cx, &authors);
    // ⌘Z again: the author's own step under it.
    undo_in_bench(&bench, cx, false);
    assert_eq!(mine(&e), original);
    copy_becomes(&e, cx, &original);
    // ⇧⌘Z twice: the author's step, then the Agent's change again.
    undo_in_bench(&bench, cx, true);
    undo_in_bench(&bench, cx, true);
    assert_eq!(mine(&e), agents);
    copy_becomes(&e, cx, &agents);
}

/// CW 1, the workbench closed: the Agent's latest change is the first step
/// back when it opens (from the Agent's receipt); ⌘Z puts the module before
/// it back, the book's copy with it. A change that is not the Agent's, made
/// while it is open, clears the Agent's steps.
#[gpui::test]
fn the_agents_change_made_before_the_workbench_opens_is_its_first_step_back(
    cx: &mut TestAppContext,
) {
    let e = env();
    let original = mine(&e);
    // Two changes of the Agent's: the later one is the step back.
    let first = dr_view_module_bench::edit::rename(&original, "伏笔（第一次）").unwrap();
    agent_writes(&e, 1, &first);
    let second = dr_view_module_bench::edit::remove_block(&first, "line").unwrap();
    agent_writes(&e, 2, &second);
    let (view, cx) = workspace(cx, &e);
    copy_becomes(&e, cx, &second);
    let bench = open_bench(&view, &e, cx);
    assert_eq!(bench.read_with(cx, |b, _| b.value.clone()), Some(second));
    assert_eq!(
        bench.read_with(cx, |b, _| b.undo_top().cloned()),
        Some(first.clone()),
        "what the Agent's last change replaced"
    );
    undo_in_bench(&bench, cx, false);
    assert_eq!(mine(&e), first);
    copy_becomes(&e, cx, &first);
    assert!(
        !bench.read_with(cx, |b, _| b.can_undo()),
        "only the latest change of the Agent's"
    );
    // The Agent changes it while it is open, then a change that is not the
    // Agent's (another window, another device): the steps are cleared.
    let third = dr_view_module_bench::edit::rename(&first, "伏笔（第三次）").unwrap();
    agent_writes(&e, 3, &third);
    let b = bench.clone();
    until(cx, "the Agent's step", move |cx| {
        b.read_with(cx, |b, _| b.can_undo() && b.is_settled())
    });
    let fourth = dr_view_module_bench::edit::rename(&third, "伏笔（别处）").unwrap();
    call(
        &e.ws,
        "custom_module.update",
        json!({"id": e.module, "value": serde_json::to_value(&fourth).unwrap()}),
    );
    let (b, want) = (bench.clone(), fourth.clone());
    until(cx, "the change made elsewhere", move |cx| {
        b.read_with(cx, |b, _| b.value.as_ref() == Some(&want) && b.is_settled())
    });
    assert!(!bench.read_with(cx, |b, _| b.can_undo()));
}

/// CW 1: a change that is not the Agent's after the Agent's last one (the
/// author's elsewhere, another device): the workbench opens with nothing to
/// take back.
#[gpui::test]
fn a_change_after_the_agents_leaves_no_step_when_the_workbench_opens(cx: &mut TestAppContext) {
    let e = env();
    let original = mine(&e);
    let agents = dr_view_module_bench::edit::rename(&original, "伏笔（Agent）").unwrap();
    agent_writes(&e, 1, &agents);
    let authors = dr_view_module_bench::edit::rename(&agents, "伏笔（作者）").unwrap();
    call(
        &e.ws,
        "custom_module.update",
        json!({"id": e.module, "value": serde_json::to_value(&authors).unwrap()}),
    );
    let (view, cx) = workspace(cx, &e);
    let bench = open_bench(&view, &e, cx);
    assert_eq!(bench.read_with(cx, |b, _| b.value.clone()), Some(authors));
    assert!(!bench.read_with(cx, |b, _| b.can_undo()));
}

/// CW 2: images dropped or pasted on the paper go to the Agent (the shell's
/// 「Agent」 tab, its composer: here a stand-in records them); the right
/// column opens on 「Agent」. Text on the clipboard is not taken.
#[gpui::test]
fn images_dropped_or_pasted_on_the_paper_go_to_the_agent(cx: &mut TestAppContext) {
    let e = env();
    let taken: std::rc::Rc<std::cell::RefCell<Vec<dr_shell::pages::AgentImages>>> =
        Default::default();
    let (view, cx) = workspace(cx, &e);
    let seen = taken.clone();
    cx.update(|_, cx| {
        dr_shell::pages::set_companion(cx, |_, _, cx| dr_shell::pages::LeftPanel {
            head: cx.new(|_| Blank).into(),
            body: cx.new(|_| Blank).into(),
        });
        dr_shell::pages::set_agent_images(cx, move |_, images, _| seen.borrow_mut().push(images));
    });
    let bench = open_bench(&view, &e, cx);
    until(cx, "the paper", |cx| shown(cx, "module-bench"));
    // The right column closed first.
    view.update_in(cx, |ws, window, cx| ws.toggle_right(window, cx));
    until(cx, "the right column closed", |cx| {
        !shown(cx, "right-page-tab-row")
    });
    assert!(!view.read_with(cx, |ws, _| ws.right.open));
    // A sketch dropped on the paper.
    let sketch = e._dir.path().join("sketch.png");
    std::fs::write(&sketch, dr_testkit::media::png(64, 40)).unwrap();
    let at = bounds(cx, "module-bench").unwrap().center();
    cx.update(|window, cx| {
        window.dispatch_event(
            gpui::PlatformInput::FileDrop(gpui::FileDropEvent::Entered {
                position: at,
                paths: gpui::ExternalPaths([sketch.clone()].into_iter().collect()),
            }),
            cx,
        );
        window.dispatch_event(
            gpui::PlatformInput::FileDrop(gpui::FileDropEvent::Submit { position: at }),
            cx,
        );
        window.dispatch_event(
            gpui::PlatformInput::FileDrop(gpui::FileDropEvent::Ended),
            cx,
        );
    });
    draw(cx);
    assert_eq!(
        taken.borrow().as_slice(),
        [dr_shell::pages::AgentImages::Files(vec![sketch])]
    );
    assert!(
        view.read_with(cx, |ws, _| ws.right.open),
        "the column opens"
    );
    assert_eq!(
        view.read_with(cx, |ws, _| ws.page_tab()).as_deref(),
        Some("agent")
    );
    // A picture pasted (the test platform's clipboard).
    let png = dr_testkit::media::png(30, 20);
    cx.update(|_, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_image(&gpui::Image::from_bytes(
            gpui::ImageFormat::Png,
            png.clone(),
        )))
    });
    cx.update(|window, cx| {
        let focus = bench.read(cx).focus.clone();
        focus.focus(window, cx);
    });
    cx.dispatch_action(dr_shell::actions::Paste);
    draw(cx);
    assert_eq!(taken.borrow().len(), 2);
    assert_eq!(
        taken.borrow()[1],
        dr_shell::pages::AgentImages::Bytes(vec![png])
    );
    // Words on the clipboard are not the Agent's.
    cx.update(|_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("潮声".into())));
    cx.dispatch_action(dr_shell::actions::Paste);
    draw(cx);
    assert_eq!(taken.borrow().len(), 2);
}

/// A view that draws nothing (the stand-in 「Agent」 tab).
struct Blank;

impl gpui::Render for Blank {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        gpui::div()
    }
}

/// CW 3 and 4: the workbench's paper has no tools in its corner (an entry
/// page keeps them), and its pill rests as 「线装」 in the dock.
/// The page in front scrolled down under the pointer.
fn read_on(cx: &mut VisualTestContext) {
    draw(cx);
    let at = gpui::point(px(700.0), px(200.0));
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_event(gpui::ScrollEvent {
        position: at,
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-120.0))),
        modifiers: Modifiers::none(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    draw(cx);
}

#[gpui::test]
fn the_paper_has_no_corner_tools_and_the_pill_rests_stitched(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = workspace(cx, &e);
    let entry = Target::Entry {
        id: e.entry.parse().unwrap(),
        module: None,
    };
    view.update(cx, |ws, cx| ws.open(entry.clone(), Open::KEEP, cx));
    until(cx, "an entry page's corner", |cx| shown(cx, "paper-corner"));
    let _bench = open_bench(&view, &e, cx);
    until(cx, "the paper", |cx| shown(cx, "module-bench"));
    assert!(!shown(cx, "paper-corner"), "no tools in the paper's corner");
    // The page read on, its own pill keeps its name in the folded row.
    cx.simulate_resize(size(px(1440.0), px(300.0)));
    let icon = format!("dock-icon-{}", module_target(&e).key());
    let entry_icon = format!("dock-icon-entry:{}", e.entry);
    read_on(cx);
    assert!(!shown(cx, &icon), "the open page is no mark");
    // From another page read on, the workbench's mark is 「线装」.
    view.update(cx, |ws, cx| ws.open(entry, Open::KEEP, cx));
    until(cx, "the entry's page again", |cx| shown(cx, "paper-corner"));
    read_on(cx);
    until(cx, "the resting dock", move |cx| shown(cx, &icon));
    assert!(!shown(cx, &entry_icon), "an entry rests as its own mark");
}

#[gpui::test]
fn closing_the_pill_and_leaving_the_book_drop_the_workbench_entity(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = workspace(cx, &e);
    let weak = {
        let bench = open_bench(&view, &e, cx);
        until(cx, "the workbench is drawn", |cx| shown(cx, "module-bench"));
        bench.downgrade()
    };
    // Close the workbench pill and draw so GPUI drops its rendered frame too.
    view.update(cx, |ws, cx| {
        ws.nav.forget(&module_target(&e));
        cx.notify();
    });
    until(cx, "workbench closed", |cx| !shown(cx, "module-bench"));
    draw(cx);
    draw(cx);
    assert!(
        weak.upgrade().is_none(),
        "closing the pill must release the Bench entity"
    );
}

/// r1205 F2 (the author on r1205 F's questions, 「都按推荐」; 2026-12-05:
/// 「应该整个编辑器都能触发滚动。」): the workbench's paper, taller than the
/// window, scrolls from the desk beside it as from the paper itself; a
/// sideways swipe there does what it does over the paper. Before, the desk
/// beside it took no wheel.
#[gpui::test]
fn the_wheel_over_the_desk_beside_the_workbench_scrolls_it(cx: &mut TestAppContext) {
    let e = env();
    let (view, cx) = workspace(cx, &e);
    let _bench = open_bench(&view, &e, cx);
    cx.simulate_resize(size(px(2400.0), px(240.0)));
    until(cx, "the workbench's paper", |cx| {
        shown(cx, "module-bench-preview")
    });
    let page = bounds(cx, "module-bench").unwrap();
    let column = bounds(cx, &format!("paper-{}", module_target(&e).key())).unwrap();
    let preview = bounds(cx, "module-bench-preview").unwrap();
    // With the 90 the paper keeps under its last row, room for 150.
    assert!(
        preview.bottom() > page.bottom() + px(60.0),
        "the workbench is taller than the window: {preview:?} in {page:?}"
    );
    let right = bounds(cx, "right-page-tab-row").expect("the workbench's right column");
    let desk = gpui::point(column.right() + px(60.0), px(160.0));
    assert!(
        desk.x < right.left() - px(20.0),
        "desk right of the paper: {column:?}, the column at {right:?}"
    );
    let wheel = |cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>, dx: f32, dy: f32| {
        cx.simulate_mouse_move(at, None, Modifiers::none());
        draw(cx);
        cx.simulate_event(gpui::ScrollEvent {
            position: at,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(dx), px(dy))),
            modifiers: Modifiers::none(),
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        });
        draw(cx);
    };
    wheel(cx, desk, 0.0, -100.0);
    let down = bounds(cx, "module-bench-preview").unwrap();
    assert_eq!(
        down.top() - preview.top(),
        px(-100.0),
        "the wheel over the desk beside the workbench"
    );
    wheel(cx, desk, -50.0, 0.0);
    assert_eq!(
        bounds(cx, "module-bench-preview").unwrap().top() - down.top(),
        px(-50.0),
        "a sideways swipe over the desk, as over the paper"
    );
}

/// What an 「Agent」 tab's composer holds, for a stand-in of it: a page's
/// words go in and out as the panel takes them.
type Composer = std::rc::Rc<std::cell::RefCell<String>>;

struct Conversation;

impl gpui::Render for Conversation {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        use gpui::{InteractiveElement as _, Styled as _};
        gpui::div()
            .debug_selector(|| "stand-in-agent".into())
            .size_full()
    }
}

/// Puts that stand-in in the app, with `wrote` in its composer.
fn stand_in_agent(cx: &mut TestAppContext, wrote: &str) -> Composer {
    let composer: Composer = std::rc::Rc::new(std::cell::RefCell::new(wrote.to_owned()));
    let held = composer.clone();
    cx.update(|cx| {
        dr_shell::pages::set_companion(cx, |_, _, cx| dr_shell::pages::LeftPanel {
            head: cx.new(|_| Blank).into(),
            body: cx.new(|_| Conversation).into(),
        });
        let offered = std::cell::RefCell::new(None::<String>);
        dr_shell::pages::set_agent_offer(cx, move |_, words, _| {
            let mut text = held.borrow_mut();
            let last = offered.replace(words.clone());
            if text.is_empty() || Some(&*text) == last.as_ref() {
                *text = words.unwrap_or_default();
            }
        });
    });
    composer
}

fn phone<'a>(
    cx: &'a mut TestAppContext,
    e: &Env,
    wrote: &str,
) -> (
    Entity<dr_shell::Workspace>,
    Composer,
    &'a mut VisualTestContext,
) {
    let composer = stand_in_agent(cx, wrote);
    cx.update(|cx| dr_ui::touch::set_phone(true, cx));
    let (view, cx) = window(cx, e, size(px(390.0), px(844.0)));
    (view, composer, cx)
}

/// On a phone the workbench is one page: the three sizes, a sample or an
/// entry of the book, the preview and the Agent under it. The blocks and the
/// look are laid out by hand, so they are not on it. A change made by the
/// Agent shows in the preview.
#[gpui::test]
fn a_phones_workbench_is_the_preview_over_the_agent(cx: &mut TestAppContext) {
    let e = env();
    let (view, _, cx) = phone(cx, &e, "");
    let pages = view.read_with(cx, |ws, _| ws.nav.tabs().len());
    let bench = open_bench(&view, &e, cx);
    until(cx, "the page", |cx| shown(cx, "phone-bench"));
    // A page over the workspace, not a pill, and none of the desktop's
    // columns.
    assert_eq!(view.read_with(cx, |ws, _| ws.nav.tabs().len()), pages);
    assert!(!view.read_with(cx, |ws, _| ws.page_panels_shown()));
    for gone in [
        "module-bench",
        "module-bench-controls",
        "right-page-tab-row",
    ] {
        assert!(!shown(cx, gone), "{gone} is not on a phone");
    }
    let preview = bounds(cx, "phone-bench-preview").unwrap();
    let agent = bounds(cx, "stand-in-agent").expect("the Agent's conversation");
    assert!(agent.top() >= preview.bottom() - px(0.5));
    assert!(agent.size.height > px(200.0));

    click(cx, "phone-bench-size-full");
    assert_eq!(bench.read_with(cx, |b, _| b.size), LookSize::Full);
    click(cx, "phone-bench-size-line");
    assert_eq!(bench.read_with(cx, |b, _| b.size), LookSize::Line);
    // An entry of the book that keeps something for it.
    until(cx, "an entry to borrow", |cx| {
        bench.read_with(cx, |b, _| b.real.is_some())
    });
    click(cx, "phone-bench-content");
    click(cx, "phone-bench-choice-1");
    assert_eq!(bench.read_with(cx, |b, _| b.content), Content::Real);
    assert!(!shown(cx, "phone-bench-choice-card"), "the card is gone");

    // A press on the preview picks nothing: there is no column to set it in.
    click(cx, "phone-bench-size-block");
    click(cx, "phone-bench-preview");
    assert_eq!(bench.read_with(cx, |b, _| b.sel_node.clone()), None);

    // The Agent makes something else of it: the preview is drawn again.
    let tall = bounds(cx, "module-bench-preview").unwrap().size.height;
    let mut next: ModuleValue = serde_json::from_str(include_str!(
        "../../dr-testkit/fixtures/modules/magic-rule.driftingmodule"
    ))
    .unwrap();
    next.name = "伏笔".to_owned();
    agent_writes(&e, 1, &next);
    until(cx, "the page to follow", |cx| {
        bench.read_with(cx, |b, _| b.name() == Some("伏笔"))
    });
    draw(cx);
    let now = bounds(cx, "module-bench-preview").unwrap().size.height;
    assert_ne!(now, tall, "another module, another height");

    click(cx, "phone-bench-back");
    assert!(!shown(cx, "phone-bench"));
    assert!(!view.read_with(cx, |ws, _| ws.has_over()));
}

/// The Agent hears which module is meant where the author sees it: its name
/// waits in an empty composer, goes with the page if nothing was added, and
/// never takes the place of what was written there.
#[gpui::test]
fn a_phones_workbench_names_the_module_in_an_empty_composer(cx: &mut TestAppContext) {
    let e = env();
    let (view, composer, cx) = phone(cx, &e, "");
    let named = format!("「{}」 ", mine(&e).name);
    open_bench(&view, &e, cx);
    until(cx, "the name", |_| *composer.borrow() == named);
    click(cx, "phone-bench-back");
    assert_eq!(*composer.borrow(), "", "taken back with the page");

    // Something was added: it is the author's now.
    open_bench(&view, &e, cx);
    until(cx, "the name again", |_| *composer.borrow() == named);
    composer.borrow_mut().push_str("每条一行");
    let wrote = composer.borrow().clone();
    click(cx, "phone-bench-back");
    assert_eq!(*composer.borrow(), wrote);
    open_bench(&view, &e, cx);
    draw(cx);
    assert_eq!(*composer.borrow(), wrote, "a draft is never written over");
}

/// 「另存一份」 on a phone: the new module's page takes the old one's place.
#[gpui::test]
fn a_phone_saves_a_copy_and_shows_it(cx: &mut TestAppContext) {
    use dr_shell::workspace::over::Over;
    let e = env();
    let (view, _, cx) = phone(cx, &e, "");
    open_bench(&view, &e, cx);
    until(cx, "the page", |cx| shown(cx, "phone-bench-save-as"));
    click(cx, "phone-bench-save-as");
    let old = Over::Module(e.module.parse().unwrap());
    until(cx, "the copy's page", |cx| {
        view.read_with(cx, |ws, _| {
            let pages: Vec<_> = ws.overs().cloned().collect();
            pages.len() == 1 && pages[0] != old
        })
    });
}

/// On the desktop too, for the workbench in front: another pill in front, a
/// fill over the paper or the pill closed, and the name goes; another
/// workbench in front, and it is that one's; the module renamed, and so is
/// it.
#[gpui::test]
fn the_workbench_in_front_names_its_module_in_an_empty_composer(cx: &mut TestAppContext) {
    let e = env();
    let composer = stand_in_agent(cx, "");
    let (view, cx) = workspace(cx, &e);
    let named = |name: &str| format!("「{name}」 ");
    let bench = open_bench(&view, &e, cx);
    let first = named(&mine(&e).name);
    until(cx, "the name", |_| *composer.borrow() == first);

    let front = |cx: &mut VisualTestContext, target: Target| {
        view.update(cx, |ws, cx| ws.open(target, Open::KEEP, cx));
    };
    let entry = Target::Entry {
        id: e.entry.parse().unwrap(),
        module: None,
    };
    front(cx, entry.clone());
    until(cx, "it goes with the workbench", |_| {
        composer.borrow().is_empty()
    });
    front(cx, module_target(&e));
    until(cx, "and comes back with it", |_| {
        *composer.borrow() == first
    });
    view.update(cx, |ws, cx| {
        assert!(ws.enter_fill_with_motion(FillPlace::Bottom, true, cx))
    });
    until(cx, "a fill covers it", |_| composer.borrow().is_empty());
    view.update(cx, |ws, cx| ws.exit_fill_with_motion(true, cx));
    until(cx, "and gives it back", |_| *composer.borrow() == first);

    bench.update(cx, |b, cx| {
        b.change(|v| dr_view_module_bench::edit::rename(v, "旧物"), cx)
    });
    let first = named("旧物");
    until(cx, "its new name", |_| *composer.borrow() == first);

    // Between two workbenches, whichever was opened first.
    let other = call(
        &e.ws,
        "custom_module.create",
        json!({"value": serde_json::from_str::<Value>(include_str!(
            "../../dr-testkit/fixtures/modules/magic-rule.driftingmodule"
        )).unwrap()}),
    );
    let name = other["name"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| {
            let id = other["id"].as_str().unwrap();
            let value = call(&e.ws, "custom_module.get", json!({"id": id}));
            value["value"]["name"].as_str().unwrap().to_owned()
        });
    let other = Target::Module(other["id"].as_str().unwrap().parse().unwrap());
    for _ in 0..2 {
        front(cx, other.clone());
        until(cx, "the other's name", |_| {
            *composer.borrow() == named(&name)
        });
        front(cx, module_target(&e));
        until(cx, "the first's name", |_| *composer.borrow() == first);
    }

    // Closed, with the other one still open behind.
    front(cx, entry);
    until(cx, "no workbench", |_| composer.borrow().is_empty());
    front(cx, module_target(&e));
    until(cx, "the first's name", |_| *composer.borrow() == first);
    view.update(cx, |ws, cx| {
        ws.nav.forget(&module_target(&e));
        ws.nav.forget(&other);
        cx.notify();
    });
    until(cx, "closed", |_| composer.borrow().is_empty());
}

/// What the author has in the composer is the author's: no name goes in
/// before it, after it or in its place, and one that was added to stays.
#[gpui::test]
fn on_the_desktop_too_a_draft_is_never_written_over(cx: &mut TestAppContext) {
    let e = env();
    let composer = stand_in_agent(cx, "先看看第三章");
    let (view, cx) = workspace(cx, &e);
    let entry = Target::Entry {
        id: e.entry.parse().unwrap(),
        module: None,
    };
    let away_and_back = |cx: &mut VisualTestContext| {
        view.update(cx, |ws, cx| ws.open(entry.clone(), Open::KEEP, cx));
        until(cx, "the entry", |cx| !shown(cx, "module-bench"));
        view.update(cx, |ws, cx| ws.open(module_target(&e), Open::KEEP, cx));
        until(cx, "the workbench", |cx| shown(cx, "module-bench"));
    };
    let bench = open_bench(&view, &e, cx);
    away_and_back(cx);
    assert_eq!(*composer.borrow(), "先看看第三章");

    composer.borrow_mut().clear();
    away_and_back(cx);
    let named = format!("「{}」 ", mine(&e).name);
    until(cx, "the name", |_| *composer.borrow() == named);
    composer.borrow_mut().push_str("每条一行");
    let wrote = composer.borrow().clone();
    bench.update(cx, |b, cx| {
        b.change(|v| dr_view_module_bench::edit::rename(v, "旧物"), cx)
    });
    settle(&bench, cx);
    away_and_back(cx);
    assert_eq!(*composer.borrow(), wrote);
}
