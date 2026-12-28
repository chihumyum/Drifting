//! UP (visual polish) regressions in the shell.
use std::time::{Duration, Instant};

use dr_shell::{
    Services, SettingsFile, ShellInfo, Workspace as Shell,
    v3::{self, Rendered},
    workspace::FillPlace,
};
use dr_workspace::Workspace;
use gpui::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, Render,
    Styled as _, TestAppContext, VisualTestContext, Window, div,
};

fn seed() -> (tempfile::TempDir, Workspace, String) {
    let dir = tempfile::tempdir().unwrap();
    let store =
        dr_store::Library::open(dir.path(), dr_workspace::library_options("0.2.0-dev")).unwrap();
    let made = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    let id = made.books[0].book_id().to_string();
    made.write_to(&store).unwrap();
    store.close().unwrap();
    let ws = Workspace::open_dir(dir.path(), "0.2.0-dev").unwrap();
    (dir, ws, id)
}

struct DummyPart;
impl Render for DummyPart {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    lib: &Workspace,
    id: &str,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    open_with_settings(cx, lib, id, SettingsFile::in_memory())
}

fn open_with_settings<'a>(
    cx: &'a mut TestAppContext,
    lib: &Workspace,
    id: &str,
    settings: SettingsFile,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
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
                book: Some(id.to_owned()),
                ..Default::default()
            },
            settings,
            cx,
        );
        dr_shell::strings::Strings::install(dr_i18n::Locale::ZhCn, cx);
        for display in ["list", "board", "grid", "island", "compact"] {
            v3::add_level_display(cx, display, move |_, _, cx| {
                Rendered::new(cx.new(|_| KindPart(display)))
            });
        }
        v3::add_level_settings(cx, |_, _, cx| Rendered::new(cx.new(|_| DummyPart)));
        v3::set_tab_canvas(cx, |host, _, cx| {
            let kind = match host.layout {
                dr_shell::v3::tab_fill::FillLayout::Island => "canvas-island",
                _ => panic!("only the islands use this host"),
            };
            Rendered::new(cx.new(|_| KindPart(kind)))
        });
    });
    let (view, cx) = cx.add_window_view(Shell::new);
    cx.update(|window, _| window.activate_window());
    (view, cx)
}

fn pump(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

/// C2's complete theme words must fit inside the real account menu, including
/// the row's existing right padding (the native English menu overflowed).
#[gpui::test]
fn account_theme_words_keep_their_menu_padding(cx: &mut TestAppContext) {
    use dr_i18n::{Locale, keys};
    use dr_ui::tokens::menu as m;
    use gpui::px;

    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    wait(&view, cx, "the book", |ws, _| ws.book.v3().is_some());
    for locale in Locale::ALL {
        let labels = cx.update(|_, cx| {
            dr_shell::strings::Strings::install(locale, cx);
            view.update(cx, |ws, cx| {
                ws.account_open = true;
                cx.notify();
            });
            [
                keys::user_menu::THEME_SYSTEM,
                keys::user_menu::THEME_LIGHT,
                keys::user_menu::THEME_DARK,
            ]
            .map(|key| dr_shell::t(cx, key))
        });
        if locale == Locale::En {
            assert_eq!(
                labels.each_ref().map(|s| s.to_string()),
                ["Follow system", "Light", "Dark"]
            );
        }
        pump(cx);
        let menu = cx.debug_bounds("workspace-account-float").unwrap();
        let mut last_right = menu.left();
        for label in labels {
            let option = dr_ui::style::child_id(&"workspace-account-theme".into(), label.clone());
            let selector = Box::leak(option.to_string().into_boxed_str());
            let bounds = cx
                .debug_bounds(selector)
                .expect("the complete theme choice");
            assert!(
                bounds.left() >= last_right,
                "theme order: {locale:?} {label}"
            );
            assert!(bounds.size.width > px(20.0), "a visible full word");
            assert!(
                bounds.right() <= menu.right() - px(m::ROW_INSET + m::ROW_PAD_X),
                "{locale:?} {label}: choice {bounds:?} must stay inside {menu:?} with row padding"
            );
            last_right = bounds.right();
        }
    }
}

fn wait(
    view: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&Shell, &App) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.executor().advance_clock(Duration::from_millis(40));
        pump(cx);
        if view.read_with(cx, |ws, cx| done(ws, cx)) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// The paper's corner (the timeline's bamboo, the page tools, the incense
/// stick) stands at the paper's bottom right. A side panel filled over the
/// whole middle column leaves no paper, and the corner stood on that panel's
/// own foot instead: over the left column's 进模板结构 and 新建模板.
#[gpui::test]
fn a_fill_over_the_paper_takes_the_corner_with_the_paper(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    wait(&view, cx, "the book", |ws, _| ws.book.v3().is_some());
    assert!(
        cx.debug_bounds("paper-corner").is_some(),
        "the corner by the paper"
    );
    for place in [FillPlace::Left, FillPlace::Right] {
        cx.update(|window, cx| {
            view.update(cx, |ws, cx| {
                ws.enter_fill(place, window, cx);
            })
        });
        wait(&view, cx, "the filled column", |ws, _| {
            ws.is_filled(place) && ws.fill_progress(place) >= 1.0
        });
        assert!(
            cx.debug_bounds("paper-corner").is_none(),
            "{place:?} filled over the paper, the corner went with it"
        );
        cx.update(|window, cx| view.update(cx, |ws, cx| ws.exit_fill(window, cx)));
        wait(&view, cx, "the paper again", |ws, _| ws.filled().is_none());
        assert!(
            cx.debug_bounds("paper-corner").is_some(),
            "the corner is back"
        );
    }
}

/// The sync mark at the paper's bottom left (a sync under way, or one that
/// failed) is the paper's other corner: a fill over the paper takes it too,
/// or it stood on the filled panel.
#[gpui::test]
fn a_fill_over_the_paper_takes_the_sync_mark_with_the_paper(cx: &mut TestAppContext) {
    use dr_shell::sync::{MarkSpec, MarkVisual, set_mark_hook};
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    cx.update(|_, cx| {
        set_mark_hook(cx, |_, _, _, _, _| {
            Some(MarkSpec {
                visual: MarkVisual::DangerExclamation,
                faded_for_typing: false,
                title: "Synthetic sync failure".into(),
                detail: "Synthetic".into(),
                meta: None,
                progress: None,
                actions: Vec::new(),
            })
        });
    });
    wait(&view, cx, "the book", |ws, _| ws.book.v3().is_some());
    let deadline = Instant::now() + Duration::from_secs(10);
    while cx.debug_bounds("paper-sync-mark").is_none() {
        cx.executor().advance_clock(Duration::from_millis(40));
        pump(cx);
        assert!(Instant::now() < deadline, "the sync mark by the paper");
    }
    for place in [FillPlace::Left, FillPlace::Right] {
        cx.update(|window, cx| {
            view.update(cx, |ws, cx| {
                ws.enter_fill(place, window, cx);
            })
        });
        wait(&view, cx, "the filled column", |ws, _| {
            ws.is_filled(place) && ws.fill_progress(place) >= 1.0
        });
        assert!(
            cx.debug_bounds("paper-sync-mark").is_none(),
            "{place:?} filled over the paper, the sync mark went with it"
        );
        cx.update(|window, cx| view.update(cx, |ws, cx| ws.exit_fill(window, cx)));
        wait(&view, cx, "the paper again", |ws, _| ws.filled().is_none());
        let deadline = Instant::now() + Duration::from_secs(10);
        while cx.debug_bounds("paper-sync-mark").is_none() {
            cx.executor().advance_clock(Duration::from_millis(40));
            pump(cx);
            assert!(Instant::now() < deadline, "the sync mark is back");
        }
    }
}

/// The paper's bottom left is the sync mark's alone, as in the 0.1 client
/// (the author, 12-03: the entry's word count there was ugly, the cloud
/// belongs there). A word-count pill stood on the same spot over the mark:
/// a press on the mark opened the Stats tab. Now nothing else is there,
/// with words counted and selected, and a press on the mark opens nothing.
#[gpui::test]
fn the_papers_bottom_left_is_the_sync_marks_alone(cx: &mut TestAppContext) {
    use dr_shell::sync::{MarkSpec, MarkVisual, set_mark_hook};
    use gpui::Modifiers;
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    wait(&view, cx, "the book", |ws, _| ws.book.v3().is_some());
    cx.update(|_, cx| {
        // What the old pill showed: the selection's words, and today's.
        dr_view_stats::LiveWords::set_selection(Some(1234), cx);
        set_mark_hook(cx, |_, _, _, _, _| {
            Some(MarkSpec {
                visual: MarkVisual::DangerExclamation,
                faded_for_typing: false,
                title: "Synthetic sync failure".into(),
                detail: "Synthetic".into(),
                meta: None,
                progress: None,
                actions: Vec::new(),
            })
        });
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    while cx.debug_bounds("paper-sync-mark").is_none() {
        cx.executor().advance_clock(Duration::from_millis(40));
        pump(cx);
        assert!(Instant::now() < deadline, "the sync mark by the paper");
    }
    assert!(view.read_with(cx, |ws, _| !ws.right.open));
    let mark = cx.debug_bounds("paper-sync-mark").unwrap();
    cx.simulate_click(mark.center(), Modifiers::none());
    pump(cx);
    assert!(
        view.read_with(cx, |ws, _| !ws.right.open),
        "nothing over the sync mark takes the press"
    );
}

/// What the round button drawn at `at` paints of its own: whether a quad
/// of its size (or its inset fill) fills its middle with `fill`, and
/// whether its resting line shows (a quad round its bounds with a visible
/// border).
fn painted_over(
    window: &Window,
    at: gpui::Bounds<gpui::Pixels>,
    fill: gpui::Background,
) -> (bool, bool) {
    let scale = window.scale_factor();
    let at = at.scale(scale);
    let middle = at.center();
    let near = |a: gpui::ScaledPixels, b: gpui::ScaledPixels| (a.0 - b.0).abs() <= scale + 0.5;
    let quads = window.painted_quads();
    let own = |q: &gpui::Quad| {
        let grown = gpui::Bounds {
            origin: gpui::point(
                gpui::ScaledPixels(at.origin.x.0 - scale - 0.5),
                gpui::ScaledPixels(at.origin.y.0 - scale - 0.5),
            ),
            size: gpui::size(
                gpui::ScaledPixels(at.size.width.0 + 2.0 * scale + 1.0),
                gpui::ScaledPixels(at.size.height.0 + 2.0 * scale + 1.0),
            ),
        };
        grown.contains(&q.bounds.origin) && grown.contains(&q.bounds.bottom_right())
    };
    let filled = quads.iter().any(|q| {
        own(q)
            && q.background == fill
            && q.bounds.contains(&middle)
            && q.content_mask.bounds.contains(&middle)
    });
    let line = quads.iter().any(|q| {
        near(q.bounds.origin.x, at.origin.x)
            && near(q.bounds.origin.y, at.origin.y)
            && near(q.bounds.size.width, at.size.width)
            && near(q.bounds.size.height, at.size.height)
            && q.border_widths.top.0 > 0.0
            && q.border_color.a > 0.0
    });
    (filled, line)
}

/// The buttons right of the traffic lights (全部项目, the Project Home, the
/// notifications, the account), with the left column shut, stand on the
/// desk as clear glass: a resting line and no fill of their own, as the
/// paper's corner and the dock's pills (the author, 2026-12-03, in place of
/// 11-14's opaque fill). Over the open column they show no glass at rest.
#[gpui::test]
fn the_buttons_by_the_traffic_lights_are_clear_glass(cx: &mut TestAppContext) {
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    wait(&view, cx, "the book", |ws, _| ws.book.v3().is_some());
    cx.update(|window, cx| {
        view.update(cx, |ws, cx| {
            if ws.left.open {
                ws.toggle_left(window, cx);
            }
        })
    });
    wait(&view, cx, "the left column shut", |ws, _| {
        !ws.left.open && ws.left.shown() <= 0.0
    });
    pump(cx);
    let buttons = ["projects", "home", "notifications", "account"]
        .map(|id| (id, cx.debug_bounds(id).expect("the button is drawn")));
    cx.update(|window, cx| {
        let p = dr_ui::Theme::of(window, cx).palette;
        for (id, at) in buttons {
            let (filled, line) = painted_over(window, at, p.page.solid().into());
            assert!(!filled, "{id}: no paper fill of its own on the desk");
            assert!(line, "{id}: a resting line on the desk");
        }
    });

    cx.update(|window, cx| view.update(cx, |ws, cx| ws.toggle_left(window, cx)));
    wait(&view, cx, "the left column open", |ws, _| {
        ws.left.shown() >= 1.0
    });
    pump(cx);
    let buttons = ["projects", "home", "notifications", "account"]
        .map(|id| (id, cx.debug_bounds(id).expect("the button is drawn")));
    cx.update(|window, cx| {
        let p = dr_ui::Theme::of(window, cx).palette;
        for (id, at) in buttons {
            let (filled, line) = painted_over(window, at, p.page.solid().into());
            assert!(!filled, "{id}: no paper fill of its own over the column");
            // The Project Home is in front: its button holds the selected
            // glass, still; the others show nothing at rest.
            assert_eq!(line, id == "home", "{id}: glass at rest over the column");
        }
    });
}

/// 2026-12-04, the author (r1204b): the upright pill on a split's seam
/// (swap, unsplit) is clear glass as the buttons by the traffic lights: a
/// resting line and no paper fill of its own, and the seam's line does not
/// run through it while it shows. It had the paper's fill.
#[gpui::test]
fn the_split_seams_pill_is_clear_glass(cx: &mut TestAppContext) {
    use dr_shell::{
        nav::{Open, Side, Tab, Target},
        workspace::{SPLIT_SEAM, SPLIT_SEAM_CONTROLS},
    };
    let (_dir, lib, id) = seed();
    let (view, cx) = open(cx, &lib, &id);
    cx.simulate_resize(gpui::size(gpui::px(1600.0), gpui::px(900.0)));
    wait(&view, cx, "the book", |ws, _| ws.book.v3().is_some());
    let targets: Vec<Target> = view.read_with(cx, |ws, _| {
        ws.book.v3().unwrap().manuscript[..2]
            .iter()
            .map(|m| Target::Entry {
                id: m.entry.parse().unwrap(),
                module: Some("mod-prose".parse().unwrap()),
            })
            .collect()
    });
    view.update(cx, |ws, cx| {
        ws.open(targets[0].clone(), Open::KEEP, cx);
        ws.open(targets[1].clone(), Open::KEEP, cx);
        ws.nav.activate(0);
        assert!(
            ws.nav.split_with(1, Side::Right),
            "the two pages side by side"
        );
        cx.notify();
    });
    pump(cx);
    let seam = cx.debug_bounds(SPLIT_SEAM).expect("the seam");
    cx.simulate_mouse_move(seam.center(), None, gpui::Modifiers::none());
    pump(cx);
    let pill = cx
        .debug_bounds(SPLIT_SEAM_CONTROLS)
        .expect("the pill under the hand");
    cx.update(|window, cx| {
        let p = dr_ui::Theme::of(window, cx).palette;
        let (filled, line) = painted_over(window, pill, p.page.solid().into());
        assert!(!filled, "no paper fill of its own over the seam");
        assert!(line, "a resting line");
        // Inside the pill (clear of its top and bottom edges, where the
        // line above and below it ends), no stretch of the seam's line.
        let scale = window.scale_factor();
        let pill = pill.scale(scale);
        let inside = gpui::Bounds {
            origin: gpui::point(
                pill.origin.x,
                gpui::ScaledPixels(pill.origin.y.0 + 2.0 * scale),
            ),
            size: gpui::size(
                pill.size.width,
                gpui::ScaledPixels(pill.size.height.0 - 4.0 * scale),
            ),
        };
        let hairline: gpui::Background = p.local_hairline().into();
        let through: Vec<_> = window
            .painted_quads()
            .into_iter()
            .filter(|q| q.background == hairline && q.bounds.intersects(&inside))
            .map(|q| q.bounds)
            .collect();
        assert!(
            through.is_empty(),
            "the seam's line stops at the pill: {through:?}"
        );
        // Nothing is drawn along the top of the half in use: the author had
        // the blue line there taken away (2026-12-28).
        let top: Vec<_> = window
            .painted_quads()
            .into_iter()
            .filter(|q| {
                q.bounds.origin.y.0 <= 0.5
                    && q.bounds.size.height.0 <= 3.0 * scale
                    && q.bounds.size.width.0 > 200.0 * scale
            })
            .map(|q| q.bounds)
            .collect();
        assert!(top.is_empty(), "a line along a half's top: {top:?}");
        // Both halves lie under it: the right one covered half of it (the
        // author, 2026-12-28: 「中间的按钮被遮挡了」).
        let quads = window.painted_quads();
        let rim = quads
            .iter()
            .filter(|q| {
                (q.bounds.size.width.0 - pill.size.width.0).abs() < scale
                    && q.bounds.contains(&inside.center())
            })
            .map(|q| q.order)
            .max()
            .expect("the pill's rim");
        let over: Vec<_> = quads
            .iter()
            .filter(|q| q.order > rim && q.bounds.size.width.0 > 200.0 * scale)
            .filter(|q| q.bounds.intersects(&pill) && q.content_mask.bounds.intersects(&pill))
            .map(|q| q.bounds)
            .collect();
        assert!(over.is_empty(), "over the pill: {over:?}");
    });
    // It stays under a hand on its edge, off the seam, and works there; what
    // is under it hears nothing.
    let edge = pill.center() + gpui::point(pill.size.width / 2.0 - gpui::px(4.0), gpui::px(-15.0));
    assert!(!seam.contains(&edge));
    cx.simulate_mouse_move(edge, None, gpui::Modifiers::none());
    pump(cx);
    assert!(cx.debug_bounds(SPLIT_SEAM_CONTROLS).is_some());
    let sides = |cx: &mut VisualTestContext| {
        view.read_with(cx, |ws, _| match ws.nav.active_tab() {
            Some(Tab::Split(split)) => {
                let of = |side| split.side(side).target.clone();
                (of(Side::Left), of(Side::Right), split.focused)
            }
            _ => panic!("a split"),
        })
    };
    let before = sides(cx);
    cx.simulate_click(edge, gpui::Modifiers::none());
    pump(cx);
    let after = sides(cx);
    assert_eq!((&after.0, &after.1), (&before.1, &before.0), "swapped");
    assert_ne!(after.2, before.2, "the same page has the focus");
    // Away from it, it goes.
    let away = pill.center() + gpui::point(gpui::px(200.0), gpui::px(0.0));
    cx.simulate_mouse_move(away, None, gpui::Modifiers::none());
    pump(cx);
    assert!(cx.debug_bounds(SPLIT_SEAM_CONTROLS).is_none());
}

/// A level display that says which kind it is, where it was drawn.
struct KindPart(&'static str);
impl Render for KindPart {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let kind = self.0;
        div()
            .debug_selector(move || format!("kind-part-{kind}"))
            .size_full()
    }
}

/// UP (kernel-v5 §15 item 50, P10): the board is the filled column's alone;
/// unfilled, a board Tab opens as the compact index (2026-12-06 作者定:
/// 「列表」 for a list, 「紧凑」 for everything else; r1204 opened it on the
/// list tree, 2026-12-05 had the compact index alone).
#[gpui::test]
fn an_unfilled_column_draws_a_board_tab_as_the_compact_index(cx: &mut TestAppContext) {
    use dr_workspace::Actor;
    use serde_json::json;
    let (_dir, lib, id) = seed();
    let root = {
        let book = dr_shell::book::Book::load(&lib, &id).unwrap();
        book.v3().unwrap().roots[0].clone()
    };
    lib.call(
        &Actor::User,
        "entry.update",
        json!({"book": id, "id": root, "overrides": {"display": "board"}}),
    )
    .unwrap();
    // The seed may have a Tab on it already (an entry has one Tab at most).
    if let Err(e) = lib.call(
        &Actor::User,
        "tab.put",
        json!({"book": id, "mount": {"kind": "entry", "entry": root}}),
    ) {
        assert!(format!("{e:?}").contains("TAB-MOUNT-ONCE"), "{e:?}");
    }
    let (view, cx) = open(cx, &lib, &id);
    cx.update(|_, cx| {
        for kind in ["list", "board", "grid", "island", "compact"] {
            v3::add_level_display(cx, kind, move |_, _, cx| {
                Rendered::new(cx.new(|_| KindPart(kind)))
            });
        }
    });
    wait(&view, cx, "the book", |ws, _| ws.book.v3().is_some());
    cx.update(|window, cx| {
        view.update(cx, |ws, cx| {
            if !ws.left.open {
                ws.toggle_left(window, cx);
            }
        })
    });
    wait(&view, cx, "the left column", |ws, _| {
        ws.v3_sidebar.is_some() && ws.left.shown() >= 1.0
    });
    let sidebar = view.read_with(cx, |ws, _| ws.v3_sidebar.clone().unwrap());
    let tab = root.clone();
    sidebar.update(cx, |s, cx| s.select(&tab, cx));
    wait(&view, cx, "the Tab's index", |_, _| true);
    let deadline = Instant::now() + Duration::from_secs(10);
    while cx.debug_bounds("kind-part-compact").is_none() {
        cx.executor().advance_clock(Duration::from_millis(40));
        pump(cx);
        assert!(
            Instant::now() < deadline,
            "the board Tab drew {:?} unfilled",
            ["board", "list", "grid", "island"].iter().find(|k| cx
                .debug_bounds(Box::leak(format!("kind-part-{k}").into_boxed_str()))
                .is_some())
        );
    }
    assert!(cx.debug_bounds("kind-part-board").is_none());
}

fn drawn_kind(cx: &mut VisualTestContext, kind: &'static str) {
    let selector: &'static str = Box::leak(format!("kind-part-{kind}").into_boxed_str());
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.executor().advance_clock(Duration::from_millis(40));
        pump(cx);
        if cx
            .debug_bounds(selector)
            .is_some_and(|b| b.size.width > gpui::px(0.0) && b.size.height > gpui::px(0.0))
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the routed {kind} surface was not drawn"
        );
    }
    for other in [
        "list",
        "board",
        "grid",
        "island",
        "compact",
        "canvas-island",
    ] {
        if other != kind {
            let selector: &'static str = Box::leak(format!("kind-part-{other}").into_boxed_str());
            assert!(
                cx.debug_bounds(selector).is_none(),
                "{other} was also drawn with {kind}"
            );
        }
    }
}

/// Actual shell routing for both of a Tab's switches: unfilled 「列表」 and
/// 「紧凑」, filled the board and the islands, each Tab first on what its
/// entry's `display` gives (列表 → 列表, 网格和紧凑索引 → 紧凑; a Tab on
/// islands fills with them), then on what was chosen, through fill / exit /
/// refill, followed by a fresh app context using the saved device settings
/// (2026-12-06 作者定: the filled 「关系」 went, the unfilled list came back;
/// 2026-12-05 to 12-06 the unfilled column had the compact index alone). The
/// registered parts identify their real host; the real displays are
/// exercised in dr-view-elements.
#[gpui::test]
fn every_choice_of_both_switches_survives_round_trips_and_device_restore(
    cx: &mut TestAppContext,
    again: &mut TestAppContext,
) {
    use dr_shell::v3::tab_fill::{FillLayout, UnfilledLayout};
    use dr_workspace::Actor;
    use serde_json::json;
    let (_dir, lib, book) = seed();
    let settings = tempfile::tempdir().unwrap();
    let raw = ["list", "grid", "island"];
    // What each Tab opens on before it is ever switched…
    let unfilled_first = ["list", "compact", "compact"];
    let filled_first = ["board", "board", "canvas-island"];
    // … and what it is switched to.
    let unfilled = [
        UnfilledLayout::Compact,
        UnfilledLayout::List,
        UnfilledLayout::List,
    ];
    let unfilled_kind = ["compact", "list", "list"];
    let filled = [FillLayout::Island, FillLayout::Island, FillLayout::Board];
    let filled_kind = ["canvas-island", "canvas-island", "board"];
    let mut entries = Vec::new();
    for (i, display) in raw.iter().enumerate() {
        let made = lib.call(&Actor::User, "entry.create", json!({"book": book, "template": "tpl-group", "title": format!("合成摆法{i}"), "level": true})).unwrap();
        let entry = made["output"]["id"].as_str().unwrap().to_owned();
        lib.call(
            &Actor::User,
            "entry.update",
            json!({"book": book, "id": entry, "overrides": {"display": display}}),
        )
        .unwrap();
        lib.call(
            &Actor::User,
            "tab.put",
            json!({"book": book, "mount": {"kind": "entry", "entry": entry}}),
        )
        .unwrap();
        entries.push(entry);
    }
    let (view, cx) = open_with_settings(cx, &lib, &book, SettingsFile::open(settings.path()));
    wait(&view, cx, "the loaded book", |ws, _| {
        ws.book.v3().is_some() && ws.book_memory_ready()
    });
    view.update_in(cx, |ws, window, cx| {
        if !ws.left.open {
            ws.toggle_left(window, cx);
        }
    });
    wait(&view, cx, "the open left column", |ws, _| {
        ws.v3_sidebar.is_some() && ws.left.shown() >= 1.0
    });
    let sidebar = view.read_with(cx, |ws, _| ws.v3_sidebar.clone().unwrap());
    let mut tab_ids = Vec::new();
    for i in 0..raw.len() {
        sidebar.update(cx, |s, cx| s.select(&entries[i], cx));
        tab_ids.push(sidebar.read_with(cx, |s, cx| {
            s.state(cx)["selected"].as_str().unwrap().to_owned()
        }));
        drawn_kind(cx, unfilled_first[i]);
        sidebar.update(cx, |s, cx| s.choose_unfilled_layout(unfilled[i], cx));
        drawn_kind(cx, unfilled_kind[i]);
        view.update_in(cx, |ws, window, cx| {
            ws.enter_fill(FillPlace::Left, window, cx)
        });
        wait(&view, cx, "filled", |ws, _| {
            ws.is_filled(FillPlace::Left) && ws.fill_progress(FillPlace::Left) >= 1.0
        });
        drawn_kind(cx, filled_first[i]);
        sidebar.update(cx, |s, cx| s.choose_fill_layout(filled[i], cx));
        drawn_kind(cx, filled_kind[i]);
        view.update_in(cx, |ws, window, cx| ws.exit_fill(window, cx));
        wait(&view, cx, "unfilled", |ws, _| ws.filled().is_none());
        drawn_kind(cx, unfilled_kind[i]);
        view.update_in(cx, |ws, window, cx| {
            ws.enter_fill(FillPlace::Left, window, cx)
        });
        wait(&view, cx, "refilled", |ws, _| {
            ws.is_filled(FillPlace::Left) && ws.fill_progress(FillPlace::Left) >= 1.0
        });
        drawn_kind(cx, filled_kind[i]);
        view.update_in(cx, |ws, window, cx| ws.exit_fill(window, cx));
        wait(&view, cx, "unfilled again", |ws, _| ws.filled().is_none());
    }
    view.update(cx, |ws, cx| ws.store_layout(cx));
    cx.update(|_, cx| dr_shell::Settings::flush(cx));
    let saved = SettingsFile::open(settings.path());
    for i in 0..raw.len() {
        let layout = saved.layout(&book).unwrap();
        assert_eq!(
            layout["tab_unfilled_layouts"][&tab_ids[i]],
            json!(unfilled[i])
        );
        assert_eq!(layout["tab_fill_layouts"][&tab_ids[i]], json!(filled[i]));
    }
    let (restored, again) = open_with_settings(again, &lib, &book, saved);
    wait(&restored, again, "the restored book", |ws, _| {
        ws.book.v3().is_some() && ws.book_memory_ready() && ws.v3_sidebar.is_some()
    });
    let sidebar = restored.read_with(again, |ws, _| ws.v3_sidebar.clone().unwrap());
    for i in 0..raw.len() {
        sidebar.update(again, |s, cx| s.select(&entries[i], cx));
        drawn_kind(again, unfilled_kind[i]);
        assert_eq!(
            sidebar.read_with(again, |s, cx| s.state(cx)["unfilledLayout"].clone()),
            json!(unfilled[i])
        );
        restored.update_in(again, |ws, window, cx| {
            ws.enter_fill(FillPlace::Left, window, cx)
        });
        wait(&restored, again, "restored fill", |ws, _| {
            ws.is_filled(FillPlace::Left) && ws.fill_progress(FillPlace::Left) >= 1.0
        });
        drawn_kind(again, filled_kind[i]);
        assert_eq!(
            sidebar.read_with(again, |s, cx| s.state(cx)["fillLayout"].clone()),
            json!(filled[i])
        );
        restored.update_in(again, |ws, window, cx| ws.exit_fill(window, cx));
        wait(&restored, again, "restored unfilled", |ws, _| {
            ws.filled().is_none()
        });
        drawn_kind(again, unfilled_kind[i]);
    }
    let snapshot = dr_shell::book::Book::load(&lib, &book).unwrap();
    for (i, entry) in entries.iter().enumerate() {
        assert_eq!(
            snapshot.v3().unwrap().levels[entry].settings.display,
            raw[i],
            "neither switch writes the entry's display"
        );
    }
}

/// 2026-12-17: 0.1's outline rail switch left hidden (`outlineRailMode`,
/// taken over at import as a device value) opens a book this device has no
/// layout for with its outline hidden; the book's own layout decides after
/// that.
#[gpui::test]
fn a_book_without_a_layout_opens_with_the_outline_the_01_switch_hid(
    cx: &mut TestAppContext,
    again: &mut TestAppContext,
) {
    let (_dir, lib, book) = seed();
    let settings = tempfile::tempdir().unwrap();
    let mut file = SettingsFile::open(settings.path());
    file.set_device_memory(
        dr_shell::settings::v1::OUTLINE_HIDDEN,
        Some(serde_json::Value::Bool(true)),
    );
    let (view, cx) = open_with_settings(cx, &lib, &book, file);
    wait(&view, cx, "the book", |ws, _| ws.book.v3().is_some());
    assert!(view.read_with(cx, |ws, _| ws.outline_hidden));
    // Shown again in this book and its layout kept (opening the left column
    // marks the layout changed): the book's layout wins from now on.
    view.update_in(cx, |ws, window, cx| {
        ws.outline_hidden = false;
        ws.toggle_left(window, cx);
    });
    pump(cx);
    view.update(cx, |ws, cx| ws.store_layout(cx));
    cx.update(|_, cx| dr_shell::Settings::flush(cx));
    let (restored, again) =
        open_with_settings(again, &lib, &book, SettingsFile::open(settings.path()));
    wait(&restored, again, "the book again", |ws, _| {
        ws.book.v3().is_some()
    });
    assert!(!restored.read_with(again, |ws, _| ws.outline_hidden));
}
