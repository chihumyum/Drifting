//! The plot planner on GPUI's test platform, over a real library (F3 over
//! dr-store) seeded with dr-testkit's 《阿Q正传》: its fourth chapter has a
//! 4 × 4 grid, the others none.
//!
//! - The grid is read: lanes, columns, slips; typing in a slip is stored
//!   400 ms after the last key, as typed.
//! - Headers: insert before and after, move back and forward, rename,
//!   delete with the slips (the last column stays); each reaches F3 in
//!   order.
//! - A chapter without a grid shows the empty 3 × 3 one; the first edits
//!   (typed before it is stored, and a new column) store it with the slip
//!   in the right place.
//! - The grip sizes the cells within the bounds and fixes their shape; 清空
//!   empties labels and slips, rows and columns stay.
//! - A shape set by hand is kept per grid on this device (`local_state`,
//!   tied to the book) and known when the grid opens again.
//! - 适应 pressed again puts back the size and scroll it replaced, unless
//!   the author sized the cells or scrolled the grid since: then it fits
//!   afresh.
//! - Another writer's change shows (F3's events) and typing in another slip
//!   is stored beside it; what the author typed where someone else wrote
//!   meanwhile stays in view until the author asks for it to be stored.
//! - ⌘Z right after pasting a block takes the block back; text without a tab
//!   goes into the slip it is pasted in.
//! - 清空 asks first, as the workspace window's dialog; Esc closes the
//!   question and nothing is emptied.

use std::time::{Duration, Instant};

use dr_shell::{Services, SettingsFile, ShellInfo};
use dr_ui::sand;
use dr_view_plot::{
    CellSize, Field, PlannerHost, PlotPlanner, RATIO_SCOPE, STORE_AFTER, ratio_key,
};
use dr_workspace::Workspace as Library;
use dr_workspace::commands::v3::plot::{Axis, PlotGridInfo};
use gpui::{AppContext as _, Entity, Focusable as _, TestAppContext, VisualTestContext, point, px};

const VERSION: &str = "0.2.0-dev";

struct Setup {
    _dir: tempfile::TempDir,
    lib: Library,
    book: String,
    /// The chapters in reading order.
    chapters: Vec<String>,
}

fn seeded() -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let store = dr_store::Library::open(&root, dr_workspace::library_options(VERSION)).unwrap();
    let source = dr_testkit::samples::a_q().unwrap();
    let book = dr_testkit::seed::book_to_v3(&source).unwrap();
    dr_testkit::seed::write_book_v3(&store, &book).unwrap();
    let book_id = book.book_id().to_string();
    store.close().unwrap();
    let lib = Library::open_dir(&root, VERSION).unwrap();
    let raw = lib.library().load_copy(&format!("book:{book_id}")).unwrap();
    let id = book_id.parse().unwrap();
    let borrowed = dr_doc::v3::BorrowedBookV3::new(&raw, &id).unwrap();
    let chapters = borrowed
        .view()
        .structure_snapshot()
        .book_entries()
        .into_iter()
        .map(|e| e.id.to_string())
        .collect();
    Setup {
        _dir: dir,
        lib,
        book: book_id,
        chapters,
    }
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    s: &Setup,
    chapter: usize,
) -> (Entity<PlotPlanner>, &'a mut VisualTestContext) {
    init(cx, s);
    let host = host(s, chapter);
    let (view, cx) = cx.add_window_view(move |window, cx| {
        PlotPlanner::for_module(host, "mod-plot-grid".into(), window, cx)
    });
    wait_for(cx, |cx| view.read_with(cx, |p, _| p.is_loaded()));
    (view, cx)
}

fn host(s: &Setup, chapter: usize) -> PlannerHost {
    PlannerHost {
        library: s.lib.clone(),
        book: s.book.clone(),
        node: s.chapters[chapter].clone(),
        title: "第四章".into(),
        mark: sand::Kind::Chapter(0),
        color: None,
    }
}

/// The shell over the seeded library (strings, settings, dialogs).
fn init(cx: &mut TestAppContext, s: &Setup) {
    cx.executor().allow_parking();
    let lib = s.lib.clone();
    cx.update(|cx| {
        let mut file = SettingsFile::in_memory();
        file.set(
            dr_shell::settings::registry::UI_LOCALE,
            "zh-CN".into(),
            None,
        )
        .ok();
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: VERSION,
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                library: Some(lib),
                ..Services::default()
            },
            file,
            cx,
        );
    });
}

/// Runs the app until `done` holds, at most thirty seconds.
fn wait_for(cx: &mut VisualTestContext, done: impl Fn(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Lets the typing be stored and every write reach F3.
fn settle(view: &Entity<PlotPlanner>, cx: &mut VisualTestContext) {
    cx.executor()
        .advance_clock(STORE_AFTER + Duration::from_millis(50));
    wait_for(cx, |cx| view.read_with(cx, |p, _| p.is_settled()));
}

fn stored(s: &Setup, chapter: usize) -> PlotGridInfo {
    dr_view_plot::v3::read(&s.lib, &s.book, &s.chapters[chapter], "mod-plot-grid").unwrap()
}

fn labels(lines: &[dr_workspace::commands::v3::plot::LineInfo]) -> Vec<String> {
    lines.iter().map(|l| l.label.clone()).collect()
}

fn cell_text(info: &PlotGridInfo, row: &str, col: &str) -> String {
    info.cells
        .iter()
        .find(|c| c.row == row && c.column == col)
        .map(|c| c.text.clone())
        .unwrap_or_default()
}

/// Types `text` into `field` as the keyboard would.
fn type_into(view: &Entity<PlotPlanner>, field: Field, text: &str, cx: &mut VisualTestContext) {
    let area = view
        .read_with(cx, |p, _| p.field(&field))
        .expect("the field is made");
    cx.update(|window, cx| {
        let handle = area.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
    });
    cx.run_until_parked();
    cx.simulate_input(text);
}

#[gpui::test]
fn the_sample_grid_is_read_and_a_slip_is_stored_as_typed(cx: &mut TestAppContext) {
    let s = seeded();
    let (view, cx) = open(cx, &s, 3);
    let grid = view.read_with(cx, |p, _| p.grid().clone());
    assert!(grid.exists);
    let rows: Vec<&str> = grid.rows.iter().map(|l| l.label.as_str()).collect();
    assert_eq!(rows, ["阿Q", "吴妈", "赵家", "地保"]);
    let cols: Vec<&str> = grid.cols.iter().map(|l| l.label.as_str()).collect();
    assert_eq!(cols, ["舂米之前", "一跪", "竹杠", "五条件"]);
    let (r0, c1) = (grid.rows[0].id.clone(), grid.cols[1].id.clone());
    assert_eq!(grid.cell(&r0, &c1), "对吴妈跪下：“我和你困觉！”");
    // Every label and slip has its field, showing the grid's text.
    let area = view
        .read_with(cx, |p, _| p.field(&Field::Cell(r0.clone(), c1.clone())))
        .unwrap();
    assert_eq!(
        area.read_with(cx, |a, _| a.text()),
        "对吴妈跪下：“我和你困觉！”"
    );

    // An empty slip (吴妈 × 五条件): typed, stored after the pause.
    let (r1, c3) = (grid.rows[1].id.clone(), grid.cols[3].id.clone());
    type_into(&view, Field::Cell(r1.clone(), c3.clone()), "答应了", cx);
    assert_eq!(
        view.read_with(cx, |p, _| p.grid().cell(&r1, &c3).to_owned()),
        "答应了"
    );
    assert_eq!(cell_text(&stored(&s, 3), &r1, &c3), "");
    settle(&view, cx);
    assert_eq!(cell_text(&stored(&s, 3), &r1, &c3), "答应了");
}

#[gpui::test]
fn a_narrow_slip_wraps_its_closing_marks_and_resize_keeps_the_text(cx: &mut TestAppContext) {
    let s = seeded();
    let (view, cx) = open(cx, &s, 3);
    let grid = view.read_with(cx, |p, _| p.grid().clone());
    let (row, col) = (grid.rows[0].id.clone(), grid.cols[1].id.clone());
    let text = grid.cell(&row, &col).to_owned();
    assert_eq!(text, "对吴妈跪下：“我和你困觉！”");
    let area = view
        .read_with(cx, |p, _| p.field(&Field::Cell(row.clone(), col.clone())))
        .unwrap();
    for (w, rows) in [(120.0, 2), (184.0, 1), (120.0, 2)] {
        view.update_in(cx, |p, window, cx| {
            p.set_size(CellSize { w, h: 96.0 }, true, window, cx)
        });
        settle(&view, cx);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(area.read_with(cx, |a, _| a.rows()), rows);
        assert_eq!(area.read_with(cx, |a, _| a.text()), text);
        assert_eq!(cell_text(&stored(&s, 3), &row, &col), text);
    }
}

/// Draws the window as it is now.
fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

/// The slip of `row` × `col` as last drawn.
fn slip_bounds(row: &str, col: &str, cx: &mut VisualTestContext) -> gpui::Bounds<gpui::Pixels> {
    cx.debug_bounds(Box::leak(format!("plot-slip-{row}-{col}").into_boxed_str()))
        .expect("the slip is drawn")
}

/// A press anywhere on a slip types into it, not only on its first row (the
/// author's smoke test: a press in the middle pressed the glass and left
/// the slip unfocused). The middle of an empty slip, the bottom-right of a
/// written one: the caret nearest the point, here the end of the text.
#[gpui::test]
fn a_press_anywhere_on_a_slip_types_into_it(cx: &mut TestAppContext) {
    let s = seeded();
    let (view, cx) = open(cx, &s, 3);
    let grid = view.read_with(cx, |p, _| p.grid().clone());
    let field_of = |r: &str, c: &str, cx: &mut VisualTestContext| {
        view.read_with(cx, |p, _| p.field(&Field::Cell(r.into(), c.into())))
            .expect("the field is made")
    };
    let focused = |area: &Entity<dr_ui::input::TextArea>, cx: &mut VisualTestContext| {
        cx.update(|window, cx| area.read(cx).focus_handle(cx).is_focused(window))
    };
    draw(cx);

    // The middle of an empty slip (吴妈 × 五条件), well below its one row.
    let (r1, c3) = (grid.rows[1].id.clone(), grid.cols[3].id.clone());
    let empty = field_of(&r1, &c3, cx);
    let bounds = slip_bounds(&r1, &c3, cx);
    let row_h = empty
        .read_with(cx, |a, _| a.offset_bounds(0))
        .map(|b| b.size.height);
    assert!(
        row_h.is_some_and(|h| bounds.size.height > h * 2.0),
        "the slip is taller than its text, so its middle is off the text"
    );
    cx.simulate_click(bounds.center(), gpui::Modifiers::none());
    draw(cx);
    assert!(
        focused(&empty, cx),
        "a press in the middle types into the slip"
    );
    cx.simulate_input("答应了");
    assert_eq!(
        view.read_with(cx, |p, _| p.grid().cell(&r1, &c3).to_owned()),
        "答应了"
    );

    // The bottom-right corner of a written slip (阿Q × 一跪): the caret
    // after the last character, as a press past the end of the last row.
    let (r0, c1) = (grid.rows[0].id.clone(), grid.cols[1].id.clone());
    let written = field_of(&r0, &c1, cx);
    let text = written.read_with(cx, |a, _| a.text());
    let bounds = slip_bounds(&r0, &c1, cx);
    let corner = bounds.bottom_right() - point(px(3.0), px(3.0));
    cx.simulate_click(corner, gpui::Modifiers::none());
    draw(cx);
    assert!(
        focused(&written, cx),
        "a press in the corner types into the slip"
    );
    assert!(!focused(&empty, cx));
    assert_eq!(
        written.read_with(cx, |a, _| a.composer().selection()),
        text.len()..text.len()
    );
    cx.simulate_input("。");
    assert_eq!(
        view.read_with(cx, |p, _| p.grid().cell(&r0, &c1).to_owned()),
        format!("{text}。")
    );
    settle(&view, cx);
    assert_eq!(cell_text(&stored(&s, 3), &r1, &c3), "答应了");
    assert_eq!(cell_text(&stored(&s, 3), &r0, &c1), format!("{text}。"));
}

/// The clipboard goes through the actual field shortcut; a module API
/// call alone would miss capture/bubble propagation and the focused field.
fn paste(text: &str, cx: &mut VisualTestContext) {
    cx.update(|_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.to_owned())));
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-v"
    } else {
        "ctrl-v"
    });
    cx.run_until_parked();
}

#[gpui::test]
fn spreadsheet_paste_grows_both_axes_and_replaces_the_focused_slip(cx: &mut TestAppContext) {
    let s = seeded();
    let (view, cx) = open(cx, &s, 3);
    let grid = view.read_with(cx, |p, _| p.grid().clone());
    let field = Field::Cell(grid.rows[3].id.clone(), grid.cols[3].id.clone());
    // Existing, still-unsaved typing must not overwrite the pasted block
    // when the debounce fires. Use the sample's existing labels as text.
    type_into(&view, field.clone(), &grid.rows[0].label, cx);
    let text = format!(
        "\t{}\r\n{}\t{}\t{}\r\n",
        grid.cols[1].label, grid.rows[0].label, grid.rows[1].label, grid.rows[2].label
    );
    paste(&text, cx);
    assert_eq!(
        view.read_with(cx, |p, cx| p.field(&field).unwrap().read(cx).text()),
        ""
    );
    settle(&view, cx);
    let info = stored(&s, 3);
    assert_eq!((info.rows.len(), info.columns.len()), (5, 6));
    let value = |r: usize, c: usize| cell_text(&info, &info.rows[r].id, &info.columns[c].id);
    assert_eq!(value(3, 3), "", "empty clipboard cell clears the old text");
    assert_eq!(value(3, 4), grid.cols[1].label);
    assert_eq!(value(4, 3), grid.rows[0].label);
    assert_eq!(value(4, 4), grid.rows[1].label);
    assert_eq!(value(4, 5), grid.rows[2].label);
    assert_eq!(value(0, 1), grid.cell(&grid.rows[0].id, &grid.cols[1].id));
    assert!(info.rows[4].label.is_empty());
    assert!(info.columns[4..].iter().all(|c| c.label.is_empty()));
}

#[gpui::test]
fn spreadsheet_paste_is_the_first_edit_and_plain_paste_still_inserts(cx: &mut TestAppContext) {
    let s = seeded();
    let (view, cx) = open(cx, &s, 0);
    let grid = view.read_with(cx, |p, _| p.grid().clone());
    assert!(
        grid.exists,
        "v3 exposes stable canonical default line ids before persistence"
    );
    let raw = s
        .lib
        .library()
        .load_copy(&format!("book:{}", s.book))
        .unwrap();
    let book = s.book.parse().unwrap();
    let b = dr_doc::v3::BorrowedBookV3::new(&raw, &book).unwrap();
    assert!(
        b.view()
            .plot_grid(
                &s.chapters[0].parse().unwrap(),
                &"mod-plot-grid".parse().unwrap()
            )
            .is_none(),
        "the paste is still the first persisted grid edit"
    );
    let field = Field::Cell(grid.rows[2].id.clone(), grid.cols[2].id.clone());
    // Focus without typing so the paste itself creates the grid.
    let area = view.read_with(cx, |p, _| p.field(&field).unwrap());
    cx.update(|window, cx| window.focus(&area.focus_handle(cx), cx));
    cx.run_until_parked();
    paste("阿Q\t吴妈\n赵家\t地保\n", cx);
    settle(&view, cx);
    let info = stored(&s, 0);
    assert_eq!((info.rows.len(), info.columns.len()), (4, 4));
    assert_eq!(
        cell_text(&info, &info.rows[2].id, &info.columns[2].id),
        "阿Q"
    );
    assert_eq!(
        cell_text(&info, &info.rows[3].id, &info.columns[3].id),
        "地保"
    );
    assert_eq!(area.read_with(cx, |a, _| a.text()), "阿Q");

    // Both ordinary paste and the next block paste keep addressing the
    // same deterministic canonical line identities after the first save.
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-right"
    } else {
        "ctrl-end"
    });
    paste("吴妈", cx);
    settle(&view, cx);
    assert_eq!(area.read_with(cx, |a, _| a.text()), "阿Q吴妈");
    assert_eq!(
        cell_text(&stored(&s, 0), &info.rows[2].id, &info.columns[2].id),
        "阿Q吴妈"
    );
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    paste("地保", cx);
    settle(&view, cx);
    assert_eq!(area.read_with(cx, |a, _| a.text()), "地保");
    paste("赵家\t\n\t\n", cx);
    settle(&view, cx);
    let info = stored(&s, 0);
    assert_eq!((info.rows.len(), info.columns.len()), (4, 4));
    assert_eq!(
        cell_text(&info, &info.rows[2].id, &info.columns[2].id),
        "赵家"
    );
    assert_eq!(
        cell_text(&info, &info.rows[3].id, &info.columns[2].id),
        "",
        "only one trailing newline is ignored"
    );
    assert_eq!(
        cell_text(&info, &info.rows[2].id, &info.columns[3].id),
        "",
        "an empty clipboard cell clears the slip"
    );
}

/// Paragraphs are text, not a column of slips: they go in at the caret, and
/// the slips below keep theirs.
#[gpui::test]
fn paragraphs_pasted_in_a_slip_stay_in_it(cx: &mut TestAppContext) {
    let s = seeded();
    let (view, cx) = open(cx, &s, 3);
    let before = stored(&s, 3);
    let (row, col) = (before.rows[0].id.clone(), before.columns[1].id.clone());
    let area = view.read_with(cx, |p, _| {
        p.field(&Field::Cell(row.clone(), col.clone())).unwrap()
    });
    cx.update(|window, cx| {
        window.focus(&area.focus_handle(cx), cx);
        area.update(cx, |a, cx| a.select_all_text(cx));
    });
    cx.run_until_parked();
    paste("地保来了。\n\n赵太爷走了。", cx);
    settle(&view, cx);
    let after = stored(&s, 3);
    assert_eq!(cell_text(&after, &row, &col), "地保来了。\n\n赵太爷走了。");
    assert_eq!(after.rows, before.rows);
    for cell in before
        .cells
        .iter()
        .filter(|c| (&c.row, &c.column) != (&row, &col))
    {
        assert_eq!(cell_text(&after, &cell.row, &cell.column), cell.text);
    }
}

/// The block is one step of the book: ⌘Z takes it back with the caret still
/// in the slip, also before it is stored.
#[gpui::test]
fn undo_right_after_a_block_paste_takes_the_block_back(cx: &mut TestAppContext) {
    let s = seeded();
    let (view, cx) = open(cx, &s, 3);
    // What the workspace does with ⌘Z: the field with the caret comes first,
    // then the book.
    let (lib, book) = (s.lib.clone(), s.book.clone());
    let in_field = std::cell::Cell::new(true);
    cx.update(|_, cx| {
        cx.on_action(move |_: &dr_shell::actions::Undo, cx| {
            if in_field.replace(!in_field.get()) {
                cx.propagate();
                return;
            }
            lib.undo_in(&dr_workspace::Actor::User, &book, None)
                .unwrap();
        });
    });
    let before = stored(&s, 3);
    let (row, col) = (before.rows[0].id.clone(), before.columns[0].id.clone());
    let area = view.read_with(cx, |p, _| p.field(&Field::Cell(row, col)).unwrap());
    let undo = if cfg!(target_os = "macos") {
        "cmd-z"
    } else {
        "ctrl-z"
    };
    for stored_first in [true, false] {
        cx.update(|window, cx| window.focus(&area.focus_handle(cx), cx));
        cx.run_until_parked();
        paste("阿Q\t吴妈\n赵家\t地保", cx);
        if stored_first {
            settle(&view, cx);
            assert_ne!(stored(&s, 3), before);
        }
        cx.simulate_keystrokes(undo);
        wait_for(cx, |cx| view.read_with(cx, |p, _| p.is_settled()));
        settle(&view, cx);
        assert_eq!(stored(&s, 3), before, "stored first: {stored_first}");
        // The book tells the page once it has written.
        let was = cell_text(&before, &before.rows[0].id, &before.columns[0].id);
        wait_for(cx, |cx| area.read_with(cx, |a, _| a.text()) == was);
    }

    // Once another slip was written in, the book's last step is that one.
    let next = Field::Cell(before.rows[1].id.clone(), before.columns[0].id.clone());
    let next = view.read_with(cx, |p, _| p.field(&next).unwrap());
    cx.update(|window, cx| window.focus(&area.focus_handle(cx), cx));
    cx.run_until_parked();
    paste("阿Q\t吴妈", cx);
    settle(&view, cx);
    cx.update(|window, cx| window.focus(&next.focus_handle(cx), cx));
    cx.run_until_parked();
    cx.simulate_input("后来");
    cx.update(|window, cx| window.focus(&area.focus_handle(cx), cx));
    settle(&view, cx);
    let after = stored(&s, 3);
    cx.simulate_keystrokes(undo);
    settle(&view, cx);
    assert_eq!(stored(&s, 3), after);
}

#[gpui::test]
fn headers_insert_move_rename_and_delete(cx: &mut TestAppContext) {
    let s = seeded();
    let (view, cx) = open(cx, &s, 3);
    let grid = view.read_with(cx, |p, _| p.grid().clone());
    let wu = grid.rows[1].id.clone();
    let di = grid.rows[3].id.clone();

    // 在上方插入一行 beside 吴妈; 下移 the last row does nothing.
    cx.update(|window, cx| {
        view.update(cx, |p, cx| p.insert_line(Axis::Row, &wu, true, window, cx))
    });
    cx.update(|window, cx| view.update(cx, |p, cx| p.move_line(Axis::Row, &di, 1, window, cx)));
    // 上移 地保 once: before 赵家.
    cx.update(|window, cx| view.update(cx, |p, cx| p.move_line(Axis::Row, &di, -1, window, cx)));
    settle(&view, cx);
    let info = stored(&s, 3);
    assert_eq!(labels(&info.rows), ["阿Q", "", "吴妈", "地保", "赵家"]);
    let new_row = info.rows[1].id.clone();

    // 重命名: the label takes the caret, its text selected; typing replaces
    // it, Enter leaves it.
    cx.update(|window, cx| view.update(cx, |p, cx| p.rename_line(Axis::Row, &new_row, window, cx)));
    cx.simulate_input("村里人");
    cx.simulate_keystrokes("enter");
    settle(&view, cx);
    assert_eq!(
        labels(&stored(&s, 3).rows),
        ["阿Q", "村里人", "吴妈", "地保", "赵家"]
    );

    // 在右侧插入一列 beside the first, then delete 一跪 with its two slips.
    let first = grid.cols[0].id.clone();
    let kneel = grid.cols[1].id.clone();
    assert_eq!(
        view.read_with(cx, |p, _| p.grid().filled(Axis::Column, &kneel)),
        2
    );
    cx.update(|window, cx| {
        view.update(cx, |p, cx| {
            p.insert_line(Axis::Column, &first, false, window, cx)
        })
    });
    cx.update(|window, cx| {
        view.update(cx, |p, cx| p.remove_line(Axis::Column, &kneel, window, cx))
    });
    settle(&view, cx);
    let info = stored(&s, 3);
    assert_eq!(labels(&info.columns), ["舂米之前", "", "竹杠", "五条件"]);
    assert!(info.cells.iter().all(|c| c.column != kneel));

    // The last column stays.
    let cols: Vec<String> = info.columns.iter().map(|c| c.id.clone()).collect();
    for id in &cols {
        cx.update(|window, cx| {
            view.update(cx, |p, cx| p.remove_line(Axis::Column, id, window, cx))
        });
    }
    settle(&view, cx);
    let info = stored(&s, 3);
    assert_eq!(info.columns.len(), 1);
    assert_eq!(info.columns[0].id, *cols.last().unwrap());
    assert_eq!(view.read_with(cx, |p, _| p.grid().cols.len()), 1);
}

/// ENT-034: the row the caret is in goes, and the keyboard goes to the grid,
/// where ⌘Z is the book's; it was left in a field that was no more.
#[gpui::test]
fn removing_the_row_with_the_caret_leaves_the_keyboard_in_the_grid(cx: &mut TestAppContext) {
    let s = seeded();
    let (view, cx) = open(cx, &s, 3);
    let row = view.read_with(cx, |p, _| p.grid().rows[0].id.clone());
    cx.update(|window, cx| view.update(cx, |p, cx| p.rename_line(Axis::Row, &row, window, cx)));
    settle(&view, cx);
    cx.update(|window, cx| view.update(cx, |p, cx| p.remove_line(Axis::Row, &row, window, cx)));
    settle(&view, cx);
    cx.update(|window, cx| {
        let grid = gpui::Focusable::focus_handle(view.read(cx), cx);
        assert_eq!(window.focused(cx), Some(grid));
    });
}

/// ENT-034: the press on a header's ⋯ put the caret in its label, where ⌘Z
/// has nothing to take back; what the menu did is the book's to undo.
#[gpui::test]
fn a_headers_menu_leaves_the_keyboard_in_the_grid(cx: &mut TestAppContext) {
    let s = seeded();
    let (view, cx) = open(cx, &s, 3);
    let row = view.read_with(cx, |p, _| p.grid().rows[0].id.clone());
    let in_grid = |view: &Entity<PlotPlanner>, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let grid = gpui::Focusable::focus_handle(view.read(cx), cx);
            window.focused(cx) == Some(grid)
        })
    };
    let menu = |view: &Entity<PlotPlanner>, cx: &mut VisualTestContext| {
        view.read_with(cx, |p, _| p.menu().is_some())
    };
    cx.update(|window, cx| view.update(cx, |p, cx| p.rename_line(Axis::Row, &row, window, cx)));
    assert!(!in_grid(&view, cx), "in the label");
    cx.update(|window, cx| view.update(cx, |p, cx| p.toggle_menu(Axis::Row, &row, window, cx)));
    settle(&view, cx);
    assert!(menu(&view, cx) && in_grid(&view, cx));
    cx.dispatch_action(dr_shell::actions::Dismiss);
    assert!(!menu(&view, cx), "Esc puts it away");
    cx.update(|window, cx| view.update(cx, |p, cx| p.toggle_menu(Axis::Row, &row, window, cx)));
    cx.update(|window, cx| view.update(cx, |p, cx| p.move_line(Axis::Row, &row, 1, window, cx)));
    settle(&view, cx);
    assert!(in_grid(&view, cx));
}

/// Y-r2c-8: where the tools' words leave the page's name nothing of the bar
/// they are icons, and words again when there is room.
#[gpui::test]
fn the_bars_tools_give_up_their_words_before_the_pages_name(cx: &mut TestAppContext) {
    let s = seeded();
    let (_view, cx) = open(cx, &s, 3);
    let width = |cx: &mut VisualTestContext, id: &'static str| {
        f32::from(cx.debug_bounds(id).expect("drawn").size.width)
    };
    let wide = width(cx, "plot-fit");
    cx.simulate_resize(gpui::size(px(320.0), px(700.0)));
    cx.run_until_parked();
    let narrow = width(cx, "plot-fit");
    assert!(narrow < 30.0 && narrow < wide, "{narrow} of {wide}");
    let bar = cx.debug_bounds("plot-bar").unwrap();
    assert!(cx.debug_bounds("plot-clear").unwrap().right() <= bar.right());
    cx.simulate_resize(gpui::size(px(1200.0), px(700.0)));
    cx.run_until_parked();
    assert_eq!(width(cx, "plot-fit"), wide);
}

/// Under a finger a row's ⋯ is always there, over the end of the header: the
/// row's name keeps clear of it, whatever its length.
#[gpui::test]
fn on_a_phone_a_rows_name_ends_before_its_menu(cx: &mut TestAppContext) {
    let s = seeded();
    let (view, cx) = open(cx, &s, 3);
    cx.update(|_, cx| dr_ui::touch::set_phone(true, cx));
    cx.simulate_resize(gpui::size(px(390.0), px(700.0)));
    draw(cx);
    let rows = view.read_with(cx, |p, _| {
        let rows = p.grid().rows.iter();
        rows.map(|row| row.id.clone()).collect::<Vec<_>>()
    });
    assert!(!rows.is_empty());
    for row in rows {
        let mut at = |what: &str| {
            let id: &'static str = format!("plot-{what}-{row}").leak();
            cx.debug_bounds(id).expect("drawn")
        };
        let (name, menu) = (at("row-label"), at("menu"));
        assert!(name.right() <= menu.left(), "{name:?} under {menu:?}");
        assert!(name.size.width > px(20.0), "{name:?}");
    }
}

#[gpui::test]
fn the_grip_sizes_the_cells_and_clear_empties_them(cx: &mut TestAppContext) {
    let s = seeded();
    let (view, cx) = open(cx, &s, 3);
    let start = view.read_with(cx, |p, _| p.grid().size);
    assert_eq!(start, CellSize { w: 184.0, h: 96.0 });

    // Four rows and four columns: the corner travels four times as far.
    view.update(cx, |p, cx| p.start_drag(point(px(500.0), px(300.0)), cx));
    view.update(cx, |p, cx| p.drag_to(point(px(580.0), px(340.0)), cx));
    assert_eq!(
        view.read_with(cx, |p, _| p.live_size()),
        Some(CellSize { w: 204.0, h: 106.0 })
    );
    // Far past the bounds: held at the most.
    view.update(cx, |p, cx| p.drag_to(point(px(5000.0), px(5000.0)), cx));
    cx.update(|window, cx| view.update(cx, |p, cx| p.end_drag(window, cx)));
    settle(&view, cx);
    let info = stored(&s, 3);
    assert_eq!((info.cell_w, info.cell_h), (440.0, 380.0));
    assert_eq!(view.read_with(cx, |p, _| p.live_size()), None);

    // 清空: labels and slips go, rows, columns and size stay.
    cx.update(|window, cx| view.update(cx, |p, cx| p.clear(window, cx)));
    settle(&view, cx);
    let info = stored(&s, 3);
    assert_eq!((info.rows.len(), info.columns.len()), (4, 4));
    assert!(
        info.rows
            .iter()
            .chain(&info.columns)
            .all(|l| l.label.is_empty())
    );
    assert!(info.cells.is_empty());
    assert_eq!((info.cell_w, info.cell_h), (440.0, 380.0));
}

#[gpui::test]
fn a_hand_set_shape_is_kept_on_this_device(cx: &mut TestAppContext) {
    let s = seeded();
    let (view, cx) = open(cx, &s, 3);
    wait_for(cx, |cx| view.read_with(cx, |p, _| p.is_ratio_settled()));
    assert_eq!(view.read_with(cx, |p, _| p.ratio()), None);
    let key = ratio_key(&format!("{}/mod-plot-grid", s.chapters[3]));
    let kept = || s.lib.library().local_get(RATIO_SCOPE, &key).unwrap();
    assert_eq!(kept(), None);

    // Sized by hand: three times as wide as high, kept for this grid and
    // tied to its book.
    cx.update(|window, cx| {
        view.update(cx, |p, cx| {
            p.set_size(CellSize { w: 300.0, h: 100.0 }, true, window, cx)
        })
    });
    settle(&view, cx);
    wait_for(cx, |_| kept().is_some());
    assert_eq!(kept().unwrap().parse::<f32>().unwrap(), 3.0);
    let rows = s
        .lib
        .library()
        .local_entries(RATIO_SCOPE, Some(&s.book))
        .unwrap();
    assert_eq!(rows.len(), 1);
    // A fit is not by hand: the shape stays.
    cx.update(|window, cx| {
        view.update(cx, |p, cx| {
            p.set_size(CellSize { w: 200.0, h: 200.0 }, false, window, cx)
        })
    });
    settle(&view, cx);
    assert_eq!(kept().unwrap().parse::<f32>().unwrap(), 3.0);

    // The grid opened again (another chapter came and went) knows it.
    let same = host(&s, 3);
    let again = cx.update(|window, cx| {
        cx.new(|cx| PlotPlanner::for_module(same, "mod-plot-grid".into(), window, cx))
    });
    wait_for(cx, |cx| {
        again.read_with(cx, |p, _| p.is_loaded() && p.is_ratio_settled())
    });
    assert_eq!(again.read_with(cx, |p, _| p.ratio()), Some(3.0));
    // Another grid has its own.
    let other = host(&s, 2);
    let other = cx.update(|window, cx| {
        cx.new(|cx| PlotPlanner::for_module(other, "mod-plot-grid".into(), window, cx))
    });
    wait_for(cx, |cx| other.read_with(cx, |p, _| p.is_ratio_settled()));
    assert_eq!(other.read_with(cx, |p, _| p.ratio()), None);
}

/// Presses 「适应」 in the panel's header.
fn press_fit(cx: &mut VisualTestContext) {
    draw(cx);
    let fit = cx.debug_bounds("plot-fit").expect("适应 is drawn");
    cx.simulate_click(fit.center(), gpui::Modifiers::none());
    draw(cx);
}

/// Scrolls the grid by `by` (negative: the table moves up and left) and
/// draws, which keeps it inside the table. One axis a gesture: the grid
/// follows only the larger part of a diagonal one.
fn scroll_grid(by: gpui::Point<gpui::Pixels>, cx: &mut VisualTestContext) {
    for step in [point(by.x, px(0.0)), point(px(0.0), by.y)] {
        if step == point(px(0.0), px(0.0)) {
            continue;
        }
        draw(cx);
        let grid = cx.debug_bounds("plot-scroll").expect("the grid is drawn");
        cx.simulate_event(gpui::ScrollEvent {
            position: grid.center(),
            delta: gpui::ScrollDelta::Pixels(step),
            ..Default::default()
        });
    }
    draw(cx);
}

/// The planner open on 第四章 (4 × 4) in a 900 × 420 window, its cells
/// sized by hand to [`BY_HAND`]: the table is larger than the panel both
/// ways.
fn sized_by_hand<'a>(
    cx: &'a mut TestAppContext,
    s: &Setup,
) -> (Entity<PlotPlanner>, &'a mut VisualTestContext) {
    let (view, cx) = open(cx, s, 3);
    cx.simulate_resize(gpui::size(px(900.0), px(420.0)));
    view.update_in(cx, |p, window, cx| p.set_size(BY_HAND, true, window, cx));
    settle(&view, cx);
    (view, cx)
}

const BY_HAND: CellSize = CellSize { w: 300.0, h: 150.0 };

/// The author's smoke test (2026-12-03): 「适应」 could not be undone. Pressed
/// again, it puts back the size and the scroll it replaced, stored; a
/// third press fits again.
#[gpui::test]
fn fit_pressed_again_goes_back_to_the_size_and_scroll_before(cx: &mut TestAppContext) {
    let s = seeded();
    let (view, cx) = sized_by_hand(cx, &s);
    scroll_grid(point(px(-120.0), px(-60.0)), cx);
    let before = view.read_with(cx, |p, _| p.scroll_offset());
    assert_eq!(before, point(px(-120.0), px(-60.0)), "scrolled both ways");
    assert!(!view.read_with(cx, |p, _| p.fit_goes_back()));

    press_fit(cx);
    let fitted = view.read_with(cx, |p, _| p.grid().size);
    assert_ne!(fitted, BY_HAND, "the cells fill the panel");
    assert!(view.read_with(cx, |p, _| p.fit_goes_back()));
    settle(&view, cx);
    let info = stored(&s, 3);
    assert_eq!(
        (info.cell_w, info.cell_h),
        (f64::from(fitted.w), f64::from(fitted.h))
    );

    press_fit(cx);
    assert_eq!(view.read_with(cx, |p, _| p.grid().size), BY_HAND);
    assert_eq!(view.read_with(cx, |p, _| p.scroll_offset()), before);
    assert!(!view.read_with(cx, |p, _| p.fit_goes_back()));
    settle(&view, cx);
    let info = stored(&s, 3);
    assert_eq!(
        (info.cell_w, info.cell_h),
        (f64::from(BY_HAND.w), f64::from(BY_HAND.h))
    );
    // Going back is not sizing by hand: the shape stays.
    assert_eq!(view.read_with(cx, |p, _| p.ratio()), Some(2.0));

    press_fit(cx);
    assert_eq!(view.read_with(cx, |p, _| p.grid().size), fitted);
    assert!(view.read_with(cx, |p, _| p.fit_goes_back()));
}

/// Once the author sizes the cells or scrolls the grid after 「适应」, it
/// fits afresh: nothing older comes back.
#[gpui::test]
fn after_sizing_or_scrolling_fit_fits_afresh(cx: &mut TestAppContext) {
    let s = seeded();
    let (view, cx) = sized_by_hand(cx, &s);
    let size = |cx: &mut VisualTestContext| view.read_with(cx, |p, _| p.grid().size);

    // Sized with the grip after the fit (4 columns: 160 px is 40 a cell).
    press_fit(cx);
    let fitted = size(cx);
    view.update(cx, |p, cx| p.start_drag(point(px(500.0), px(300.0)), cx));
    view.update(cx, |p, cx| p.drag_to(point(px(660.0), px(300.0)), cx));
    cx.update(|window, cx| view.update(cx, |p, cx| p.end_drag(window, cx)));
    let resized = CellSize {
        w: fitted.w + 40.0,
        h: fitted.h,
    };
    assert_eq!(size(cx), resized);
    assert!(!view.read_with(cx, |p, _| p.fit_goes_back()));
    press_fit(cx);
    assert_ne!(size(cx), BY_HAND, "not put back to the size before");
    // That was a fit of its own: pressed again, it goes back to the
    // grip's size.
    assert!(view.read_with(cx, |p, _| p.fit_goes_back()));
    press_fit(cx);
    assert_eq!(size(cx), resized);

    // Scrolled after the fit. Tall cells, so the fitted table is taller
    // than the panel: only its width is filled, and it scrolls down.
    let tall = CellSize { w: 120.0, h: 300.0 };
    view.update_in(cx, |p, window, cx| p.set_size(tall, true, window, cx));
    press_fit(cx);
    let fitted = size(cx);
    assert_ne!(fitted, tall);
    let fitted_at = view.read_with(cx, |p, _| p.scroll_offset());
    assert!(view.read_with(cx, |p, _| p.fit_goes_back()));
    scroll_grid(point(px(0.0), px(-100.0)), cx);
    assert_ne!(view.read_with(cx, |p, _| p.scroll_offset()), fitted_at);
    assert!(!view.read_with(cx, |p, _| p.fit_goes_back()));
    press_fit(cx);
    assert_eq!(size(cx), fitted, "fitted afresh, not put back");
    settle(&view, cx);
}

#[gpui::test]
fn another_writers_change_shows_and_typing_is_kept(cx: &mut TestAppContext) {
    let s = seeded();
    let (view, cx) = open(cx, &s, 3);
    let grid = view.read_with(cx, |p, _| p.grid().clone());
    let (r3, c0) = (grid.rows[3].id.clone(), grid.cols[0].id.clone());
    let (r2, c1) = (grid.rows[2].id.clone(), grid.cols[1].id.clone());

    // The author is typing in one slip (not stored yet) …
    type_into(&view, Field::Cell(r2.clone(), c1.clone()), "赵太爷", cx);
    // … while an Agent writes another.
    dr_view_plot::v3::write(
        &s.lib,
        &s.book,
        &s.chapters[3],
        "mod-plot-grid",
        vec![dr_view_plot::Write::Cell {
            row: r3.clone(),
            col: c0.clone(),
            text: "地保来了".into(),
        }],
    )
    .unwrap();
    settle(&view, cx);
    assert!(!view.read_with(cx, |p, _| p.save_failed()));
    let grid = view.read_with(cx, |p, _| p.grid().clone());
    assert_eq!(grid.cell(&r3, &c0), "地保来了");
    assert_eq!(grid.cell(&r2, &c1), "赵太爷");
    let info = stored(&s, 3);
    assert_eq!(cell_text(&info, &r2, &c1), "赵太爷");
    assert_eq!(cell_text(&info, &r3, &c0), "地保来了");
    let area = view
        .read_with(cx, |p, _| p.field(&Field::Cell(r3.clone(), c0.clone())))
        .unwrap();
    assert_eq!(area.read_with(cx, |a, _| a.text()), "地保来了");
}

/// Both wrote in the same slip: the author's words wait for the author, and
/// everything else goes on being stored by itself.
#[gpui::test]
fn a_slip_someone_else_wrote_in_waits_for_the_author(cx: &mut TestAppContext) {
    let s = seeded();
    let (view, cx) = open(cx, &s, 3);
    let grid = view.read_with(cx, |p, _| p.grid().clone());
    let mine = Field::Cell(grid.rows[2].id.clone(), grid.cols[1].id.clone());
    let (row, col) = (grid.rows[2].id.clone(), grid.cols[1].id.clone());
    type_into(&view, mine.clone(), "作者的字", cx);
    dr_view_plot::v3::write(
        &s.lib,
        &s.book,
        &s.chapters[3],
        "mod-plot-grid",
        vec![dr_view_plot::Write::Cell {
            row: row.clone(),
            col: col.clone(),
            text: "帮手的字".into(),
        }],
    )
    .unwrap();
    cx.executor()
        .advance_clock(STORE_AFTER + Duration::from_millis(50));
    wait_for(cx, |cx| view.read_with(cx, |p, _| p.save_failed()));
    assert_eq!(cell_text(&stored(&s, 3), &row, &col), "帮手的字");

    // Another slip: stored without asking.
    let other = Field::Cell(grid.rows[0].id.clone(), grid.cols[0].id.clone());
    type_into(&view, other, "别的一格", cx);
    cx.executor()
        .advance_clock(STORE_AFTER + Duration::from_millis(50));
    wait_for(cx, |_| {
        cell_text(&stored(&s, 3), &grid.rows[0].id, &grid.cols[0].id).contains("别的一格")
    });
    let shown = view.read_with(cx, |p, cx| p.field(&mine).unwrap().read(cx).text());
    assert!(shown.contains("作者的字"), "still in view: {shown}");
    assert!(view.read_with(cx, |p, _| p.save_failed()));

    view.update(cx, |p, cx| p.retry_save(cx));
    settle(&view, cx);
    assert_eq!(cell_text(&stored(&s, 3), &row, &col), shown);
}

#[gpui::test]
fn clear_asks_first_in_the_workspace_window(cx: &mut TestAppContext) {
    let s = seeded();
    init(cx, &s);
    let (ws, cx) = cx.add_window_view(dr_shell::Workspace::new);
    let host = host(&s, 3);
    let view = cx.update(|window, cx| {
        cx.new(|cx| PlotPlanner::for_module(host, "mod-plot-grid".into(), window, cx))
    });
    wait_for(cx, |cx| view.read_with(cx, |p, _| p.is_loaded()));

    cx.update(|window, cx| view.update(cx, |p, cx| p.ask_clear(window, cx)));
    cx.run_until_parked();
    let dialog = ws
        .read_with(cx, |w, _| w.dialog.clone())
        .expect("the question shows");
    assert!(dialog.downcast::<dr_view_plot::ClearDialog>().is_ok());
    // Esc: the question goes, nothing is emptied.
    cx.dispatch_action(dr_shell::actions::Dismiss);
    cx.run_until_parked();
    assert!(ws.read_with(cx, |w, _| w.dialog.is_none()));
    assert_eq!(stored(&s, 3).cells.len(), 11);
}

/// A grid taller than its frame scrolls first, and never with the page round
/// it (2026-12-09); at its foot the next turn of the wheel is the page's
/// (2026-12-29).
#[gpui::test]
fn a_tall_grid_scrolls_first_and_then_the_page(cx: &mut TestAppContext) {
    use gpui::{
        InteractiveElement, IntoElement, Modifiers, ParentElement, Render, ScrollDelta,
        ScrollEvent, ScrollHandle, ScrollSource, StatefulInteractiveElement, Styled, TouchPhase,
        div, point, px, size,
    };

    struct OuterPage {
        outer: ScrollHandle,
        planner: Entity<PlotPlanner>,
    }

    impl Render for OuterPage {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            div()
                .id("plot-outer-page")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&self.outer)
                .child(div().h(px(120.0)).w_full())
                .child(div().h(px(260.0)).w_full().child(self.planner.clone()))
                .child(div().h(px(1200.0)).w_full())
        }
    }

    let s = seeded();
    init(cx, &s);
    let host = host(&s, 3);
    let outer_handle = ScrollHandle::new();
    let handle_clone = outer_handle.clone();
    let (page, cx) = cx.add_window_view(move |window, cx| {
        let planner =
            cx.new(|cx| PlotPlanner::for_module(host, "mod-plot-grid".into(), window, cx));
        OuterPage {
            outer: handle_clone,
            planner,
        }
    });
    cx.simulate_resize(size(px(900.0), px(500.0)));
    let planner = page.read_with(cx, |p, _| p.planner.clone());
    wait_for(cx, |cx| planner.read_with(cx, |p, _| p.is_loaded()));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();

    let grid_box = cx
        .debug_bounds("plot-scroll")
        .expect("plot-scroll is drawn");
    let before_outer = outer_handle.offset();
    assert_eq!(before_outer.y, px(0.0));

    let turn = |by: &[f32], cx: &mut VisualTestContext| {
        let phases = std::iter::once((0.0, TouchPhase::Started));
        for (by, touch_phase) in phases.chain(by.iter().map(|by| (*by, TouchPhase::Moved))) {
            cx.simulate_event(ScrollEvent {
                position: grid_box.center(),
                delta: ScrollDelta::Pixels(point(px(0.0), px(by))),
                modifiers: Modifiers::default(),
                touch_phase,
                source: ScrollSource::Pointer,
            });
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
    };
    turn(&[-160.0, -160.0, -160.0, -160.0], cx);
    let grid = planner.read_with(cx, |p, _| p.scroll_offset());
    assert!(grid.y < px(0.0), "the grid scrolls");
    assert_eq!(outer_handle.offset().y, px(0.0), "alone, to its foot");
    turn(&[-40.0], cx);
    assert_eq!(planner.read_with(cx, |p, _| p.scroll_offset()), grid);
    assert_eq!(outer_handle.offset().y, px(-40.0), "then the page");

    // Wheel outside `plot-scroll` (on the outer page below it): outer page scrolls normally.
    cx.simulate_event(ScrollEvent {
        position: point(grid_box.center().x, grid_box.bottom() + px(40.0)),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-160.0))),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        outer_handle.offset().y < px(0.0),
        "outer page still scrolls when pointer is outside plot grid"
    );
}

/// `Density::Dense` tightens the Plot Planner bar header and rendered cell
/// heights via `Density::dock()`, while leaving the persisted grid cell size
/// unchanged and keeping `Density::Standard` identical to the baseline.
#[gpui::test]
fn dense_density_tightens_plot_bar_and_cell_heights(cx: &mut TestAppContext) {
    let s = seeded();
    let (view, cx) = open(cx, &s, 3);
    cx.simulate_resize(gpui::size(px(960.0), px(460.0)));
    draw(cx);

    let (r0, c0, stored_size) = view.read_with(cx, |p, _| {
        let g = p.grid();
        (g.rows[0].id.clone(), g.cols[0].id.clone(), g.size)
    });
    let slip_selector: &'static str = Box::leak(format!("plot-slip-{r0}-{c0}").into_boxed_str());

    let measure = |cx: &mut VisualTestContext| {
        let bar = cx.debug_bounds("plot-bar").expect("plot-bar is drawn");
        let slip = cx
            .debug_bounds(slip_selector)
            .expect("first plot slip is drawn");
        (f32::from(bar.size.height), f32::from(slip.size.height))
    };

    let std_dock = dr_ui::tokens::Density::Standard.dock();
    let dense_dock = dr_ui::tokens::Density::Dense.dock();

    let (std_bar, std_slip) = measure(cx);
    assert_eq!(std_bar, std_dock.head_height);

    cx.update(|_, cx| {
        dr_shell::Settings::update(cx, |f| {
            f.set(
                dr_shell::settings::registry::DENSITY,
                serde_json::json!("dense"),
                None,
            )
            .unwrap()
        });
    });
    cx.update(|window, _| window.refresh());
    draw(cx);

    let (dense_bar, dense_slip) = measure(cx);
    assert_eq!(dense_bar, dense_dock.head_height);
    assert!(
        dense_bar < std_bar,
        "dense bar {dense_bar} < standard bar {std_bar}"
    );
    assert!(
        dense_slip < std_slip,
        "dense cell slip {dense_slip} < standard cell slip {std_slip}"
    );
    assert_eq!(
        view.read_with(cx, |p, _| p.grid().size),
        stored_size,
        "density changes presentation without mutating stored F3 cell size"
    );

    cx.update(|_, cx| {
        dr_shell::Settings::update(cx, |f| {
            f.set(
                dr_shell::settings::registry::DENSITY,
                serde_json::json!("standard"),
                None,
            )
            .unwrap()
        });
    });
    cx.update(|window, _| window.refresh());
    draw(cx);

    let (restored_bar, restored_slip) = measure(cx);
    assert_eq!(restored_bar, std_bar);
    assert_eq!(restored_slip, std_slip);
}
