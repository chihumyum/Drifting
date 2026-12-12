//! Verifies that `Density::Dense` visibly tightens Project Home layout
//! spacing compared to `Density::Standard` while keeping every module ordered
//! and non-overlapping.

use std::time::{Duration, Instant};

use dr_shell::{Services, Settings, SettingsFile, ShellInfo, Workspace, settings::registry};
use dr_view_home::{clear_save_project_template, v3::Home};
use dr_workspace::Workspace as Library;
use gpui::{Bounds, Entity, Pixels, TestAppContext, VisualTestContext, px, size};
use serde_json::json;

fn seed_library() -> (tempfile::TempDir, Library, String) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("library");
    let store = dr_store::Library::open(&root, dr_workspace::library_options("test")).unwrap();
    let seed = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    let book = seed.books[0].book_id().to_string();
    seed.write_to(&store).unwrap();
    store.rebuild_stale_indexes().unwrap();
    store.close().unwrap();
    let lib = Library::open_dir(&root, "test").unwrap();
    (dir, lib, book)
}

fn wait(cx: &mut VisualTestContext, stage: &str, done: impl Fn(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        cx.executor().advance_clock(Duration::from_millis(40));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        if done(cx) {
            break;
        }
        assert!(Instant::now() < deadline, "home timed out: {stage}");
        std::thread::sleep(Duration::from_millis(3));
    }
}

fn open_workspace<'a>(
    cx: &'a mut TestAppContext,
    lib: &Library,
    book: &str,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let day = chrono::NaiveDate::from_ymd_opt(2026, 11, 15).unwrap();
    cx.executor().allow_parking();
    cx.update(|cx| {
        let mut settings = SettingsFile::in_memory();
        settings
            .set(registry::UI_LOCALE, "zh-CN".into(), None)
            .unwrap();
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "test",
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                library: Some(lib.clone()),
                book: Some(book.to_owned()),
                ..Default::default()
            },
            settings,
            cx,
        );
        Settings::update(cx, |s| {
            s.set(registry::UI_LOCALE, "zh-CN".into(), None).unwrap();
            s.set(registry::DENSITY, json!("standard"), None).unwrap();
        });
        clear_save_project_template(cx);
        dr_view_home::init(cx);
        dr_view_home::set_today(day, cx);
    });
    let (ws, vcx) = cx.add_window_view(Workspace::new);
    vcx.simulate_resize(size(px(1440.0), px(1400.0)));
    vcx.update(|window, _| window.activate_window());
    wait(vcx, "workspace book ready", |vcx| {
        ws.read_with(vcx, |ws, _| {
            ws.book.id == book && ws.book.v3().is_some() && ws.v3_home.is_some()
        })
    });
    ws.update(vcx, |ws, cx| ws.open_home(cx));
    let home: Entity<Home> = ws.read_with(vcx, |ws, _| {
        ws.v3_home.clone().unwrap().downcast::<Home>().unwrap()
    });
    wait(vcx, "home loaded", |vcx| {
        home.read_with(vcx, |h, _| h.loaded.is_some())
            && vcx.debug_bounds("v3-home-today").is_some()
            && vcx.debug_bounds("v3-home-continue-0-row").is_some()
            && vcx.debug_bounds("v3-home-facts").is_some()
            && vcx.debug_bounds("v3-home-project-template").is_some()
    });
    (ws, vcx)
}

fn b(vcx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    vcx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} not drawn"))
}

struct Metrics {
    top_inset: Pixels,
    numbers_gap: Pixels,
    head_to_slips: Pixels,
    column_gap: Pixels,
    slip_gap: Pixels,
    wide_gap: Pixels,
    slip_pad_x: Pixels,
    total_height: Pixels,
}

fn measure(vcx: &mut VisualTestContext) -> Metrics {
    let head = b(vcx, "v3-home-head");
    let words = b(vcx, "v3-home-words");
    let today = b(vcx, "v3-home-today-count");
    let left = b(vcx, "v3-home-left");
    let right = b(vcx, "v3-home-right");
    let continued = b(vcx, "v3-home-continue");
    let continue_row = b(vcx, "v3-home-continue-0-row");
    let whole = b(vcx, "v3-home-book");
    let facts = b(vcx, "v3-home-facts");
    let template = b(vcx, "v3-home-project-template");

    assert!(head.bottom() < left.top());
    assert_eq!(left.top(), right.top());
    assert!(left.right() < right.left());
    assert!(whole.bottom() < facts.top());
    assert!(left.bottom().max(right.bottom()) < template.top());

    Metrics {
        top_inset: head.top(),
        numbers_gap: today.left() - words.right(),
        head_to_slips: left.top() - head.bottom(),
        column_gap: right.left() - left.right(),
        slip_gap: facts.top() - whole.bottom(),
        wide_gap: template.top() - left.bottom().max(right.bottom()),
        slip_pad_x: continue_row.left() - continued.left(),
        total_height: template.bottom() - head.top(),
    }
}

#[gpui::test]
fn dense_mode_visibly_tightens_project_home_layout_spacing(cx: &mut TestAppContext) {
    let (_dir, lib, book) = seed_library();
    let (_ws, vcx) = open_workspace(cx, &lib, &book);

    let std = measure(vcx);

    vcx.update(|_, cx| {
        Settings::update(cx, |s| {
            s.set(registry::DENSITY, json!("dense"), None).unwrap();
        });
    });
    wait(vcx, "dense layout applied", |vcx| {
        let head = b(vcx, "v3-home-head");
        let left = b(vcx, "v3-home-left");
        left.top() - head.bottom() < std.head_to_slips
    });

    let dense = measure(vcx);

    assert!(
        dense.top_inset < std.top_inset,
        "top inset: dense {:?} vs standard {:?}",
        dense.top_inset,
        std.top_inset
    );
    assert!(
        dense.numbers_gap < std.numbers_gap,
        "numbers gap: dense {:?} vs standard {:?}",
        dense.numbers_gap,
        std.numbers_gap
    );
    assert!(
        dense.head_to_slips < std.head_to_slips,
        "head-to-slips gap: dense {:?} vs standard {:?}",
        dense.head_to_slips,
        std.head_to_slips
    );
    assert!(
        dense.column_gap < std.column_gap,
        "column gap: dense {:?} vs standard {:?}",
        dense.column_gap,
        std.column_gap
    );
    assert!(
        dense.slip_gap < std.slip_gap,
        "slip gap: dense {:?} vs standard {:?}",
        dense.slip_gap,
        std.slip_gap
    );
    assert!(
        dense.wide_gap < std.wide_gap,
        "wide gap: dense {:?} vs standard {:?}",
        dense.wide_gap,
        std.wide_gap
    );
    assert!(
        dense.slip_pad_x < std.slip_pad_x,
        "slip pad_x: dense {:?} vs standard {:?}",
        dense.slip_pad_x,
        std.slip_pad_x
    );
    assert!(
        dense.total_height < std.total_height,
        "total height: dense {:?} vs standard {:?}",
        dense.total_height,
        std.total_height
    );

    lib.close();
}
