//! r1206 FH (the author, 2026-12-06, 「都修」 to the supervisor's
//! recommendation): the 「字段」 rows (a `kv` module) split their slip by
//! its real width. On the detail sheet beside a filled canvas the slip is
//! narrow; the column's gutters and then the key column give way there,
//! so a short value keeps to one line (it was some 54 px wide, one word a
//! line). On an entry's page at the usual widths the rows are as they were.

use std::time::{Duration, Instant};

use dr_shell::nav::{Open, Target};
use dr_shell::pages::PageViewHost;
use dr_shell::settings::registry;
use dr_shell::{Services, Settings, SettingsFile, ShellInfo, Workspace as Shell};
use dr_view_elements::fields::{KEY_LEAST, KEY_WIDTH, VALUE_ROOM};
use dr_view_peek::{EntryPeek, Facts, Graph};
use dr_workspace::{Actor, Workspace, WorkspaceOptions, library_options};
use gpui::{
    App, AppContext as _, Bounds, Context, Entity, IntoElement, ParentElement as _, Pixels, Render,
    Styled as _, TestAppContext, VisualTestContext, Window, div, px, size,
};
use serde_json::{Value, json};

const VALUE: &str = "Rosings Park, Kent";

fn call(ws: &Workspace, name: &str, input: Value) -> Value {
    ws.call(&Actor::User, name, input)
        .unwrap_or_else(|e| panic!("{name}: {e}"))["output"]
        .clone()
}

struct Sample {
    _dir: tempfile::TempDir,
    lib: Workspace,
    book: String,
    entry: String,
}

/// A book with one entry whose 「字段」 holds 「Home」: 「Rosings Park, Kent」.
fn sample() -> Sample {
    let dir = tempfile::tempdir().unwrap();
    let lib =
        dr_store::Library::open(dir.path().join("lib"), library_options("0.2.0-dev")).unwrap();
    let lib = Workspace::open(lib, WorkspaceOptions::default()).unwrap();
    let book = call(&lib, "project.create", json!({"name": "字段样张"}))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    call(
        &lib,
        "entry_template.put",
        json!({"book": book, "template": {"id": "tpl-kv", "name": "人物", "modules": [
            {"id": "mod-kv", "kind": "kv", "name": "字段"}
        ]}}),
    );
    let entry = call(
        &lib,
        "entry.create",
        json!({"book": book, "parent": null, "title": "Lady Catherine de Bourgh",
               "template": "tpl-kv"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    call(
        &lib,
        "module.put_kv",
        json!({"book": book, "entry": entry, "module": "mod-kv",
               "row": {"id": "kv-home", "key": "Home", "value": VALUE}}),
    );
    Sample {
        _dir: dir,
        lib,
        book,
        entry,
    }
}

fn open<'a>(cx: &'a mut TestAppContext, s: &Sample) -> (Entity<Shell>, &'a mut VisualTestContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: "0.2.0-dev",
                url_scheme: "drifting-next-dev",
                forced_appearance: Some(dr_ui::Appearance::Light),
            },
            Services {
                library: Some(s.lib.clone()),
                book: Some(s.book.clone()),
                ..Services::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
        dr_shell::strings::Strings::install(dr_i18n::Locale::ZhCn, cx);
        dr_view_page::init(cx);
        dr_view_elements::init(cx);
    });
    let (ws, vcx) = cx.add_window_view(Shell::new);
    vcx.update(|window, _| window.activate_window());
    vcx.simulate_resize(size(px(1440.0), px(1000.0)));
    wait(vcx, "the book", |cx| {
        ws.read_with(cx, |w, _| w.book.v3().is_some() && w.book_memory_ready())
    });
    (ws, vcx)
}

fn pump(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

fn wait(
    cx: &mut VisualTestContext,
    what: &str,
    mut done: impl FnMut(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        pump(cx);
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The 「字段」 slip and its row's box, key and value, once drawn.
struct Row {
    slip: Bounds<Pixels>,
    row: Bounds<Pixels>,
    key: Bounds<Pixels>,
    value: Bounds<Pixels>,
}

fn row(cx: &mut VisualTestContext) -> Option<Row> {
    Some(Row {
        slip: cx.debug_bounds("v3-slip-mod-kv")?,
        row: cx.debug_bounds("kv-mod-kv-0-row")?,
        key: cx.debug_bounds("kv-mod-kv-0-key")?,
        value: cx.debug_bounds("kv-mod-kv-0-value")?,
    })
}

/// One line of the value's text (14 px at 1.6), with room to spare and
/// well short of two.
const ONE_LINE: f32 = 14.0 * 1.6 * 1.5;

fn near(a: Pixels, b: f32) -> bool {
    (f32::from(a) - b).abs() < 0.5
}

/// The slip's hairline and padding at its sides (`surface::HAIRLINE`,
/// `paper::SLIP_PAD_X`) and the text column's gutter (`PAGE_GUTTER`).
const SLIP_PAD: f32 = dr_ui::tokens::surface::HAIRLINE + dr_ui::components::paper::SLIP_PAD_X;
const GUTTER: f32 = dr_shell::workspace::editors::PAGE_GUTTER;

#[gpui::test]
fn on_the_page_at_the_usual_widths_a_kv_row_is_as_it_was(cx: &mut TestAppContext) {
    let s = sample();
    let (ws, cx) = open(cx, &s);
    let target = Target::Entry {
        id: s.entry.parse().unwrap(),
        module: None,
    };
    ws.update(cx, |w, cx| w.open(target, Open::KEEP, cx));
    wait(cx, "the 「字段」 row", |cx| row(cx).is_some());
    let set_width = |cx: &mut VisualTestContext, w: f64| {
        cx.update(|_, cx| {
            Settings::update(cx, |f| f.set(registry::PAGE_WIDTH, json!(w), None)).unwrap()
        });
        pump(cx);
        pump(cx);
    };
    // The default page (720) and a wider one: the slip's gutter inside its
    // padding, the key column 140 wide, the value the rest. These are the
    // places the row had before r1206 FH.
    for width in [720.0, 1000.0] {
        set_width(cx, width);
        let r = row(cx).expect("drawn");
        // The page is as wide as it is set, or the column when that is
        // narrower (both side columns open).
        assert!(
            r.slip.size.width >= px(720.0 * 0.8 - 0.5),
            "{width}: at least the default page's slip: {:?}",
            r.slip
        );
        let inside = f32::from(r.slip.size.width) - 2.0 * SLIP_PAD;
        assert!(
            near(r.row.left() - r.slip.left(), SLIP_PAD + GUTTER)
                && near(r.row.size.width, inside - 2.0 * GUTTER),
            "{width}: the row stands the gutter in from the slip's padding: {:?} in {:?}",
            r.row,
            r.slip
        );
        assert!(
            near(r.key.size.width, KEY_WIDTH),
            "{width}: the key column: {:?}",
            r.key
        );
        // Padding 10 and 6, the comment button and the × (18 each), three
        // gaps of 10.
        let value = f32::from(r.row.size.width) - 16.0 - KEY_WIDTH - 36.0 - 30.0;
        assert!(
            near(r.value.size.width, value),
            "{width}: the value takes the rest: {:?}, {value}",
            r.value
        );
        assert!(r.value.size.height < px(ONE_LINE), "{width}: {:?}", r.value);
    }
    // The narrowest page (480): the gutters and then the key give way, and
    // the value keeps to one line.
    set_width(cx, 480.0);
    let r = row(cx).expect("drawn");
    assert!(
        near(r.row.left() - r.slip.left(), SLIP_PAD)
            && near(r.row.right(), f32::from(r.slip.right()) - SLIP_PAD),
        "480: no gutter left: {:?} in {:?}",
        r.row,
        r.slip
    );
    assert!(
        r.key.size.width < px(KEY_WIDTH) && r.key.size.width >= px(KEY_LEAST - 0.5),
        "480: the key gave way, not under its least: {:?}",
        r.key
    );
    assert!(
        r.value.size.width >= px(VALUE_ROOM - 20.0) && r.value.size.height < px(ONE_LINE),
        "480: 「{VALUE}」 on one line: {:?}",
        r.value
    );
}

/// What a filled canvas puts its detail card in: the card at its top right,
/// the sheet at its right.
struct Canvas {
    peek: Entity<EntryPeek>,
}

impl Render for Canvas {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().relative().child(self.peek.clone())
    }
}

#[gpui::test]
fn on_the_detail_sheet_a_kv_value_keeps_to_one_line(cx: &mut TestAppContext) {
    let s = sample();
    let (ws, shell_cx) = open(cx, &s);
    let host = shell_cx.update(|_, cx: &mut App| {
        let w = ws.read(cx);
        PageViewHost {
            workspace: ws.downgrade(),
            library: s.lib.clone(),
            book_id: s.book.clone(),
            book: w.book.clone(),
        }
    });
    let facts = shell_cx.update(|_, cx: &mut App| {
        let book = ws.read(cx).book.clone();
        Facts::of(&book, &s.entry, &Graph::default(), &|_| true).expect("the entry's facts")
    });
    let (canvas, cx) = cx.add_window_view(|_, cx| Canvas {
        peek: cx.new(|cx| EntryPeek::new(Some(host), cx)),
    });
    // A filled left column's canvas in a 1280 window: the sheet's share of
    // it (0.38) is under its floor, so it is the floor, 560.
    cx.simulate_resize(size(px(1000.0), px(900.0)));
    let peek = canvas.read_with(cx, |c, _| c.peek.clone());
    peek.update(cx, |p, cx| p.show_sheet(facts, cx));
    wait(cx, "the sheet's 「字段」 row", |cx| row(cx).is_some());
    let sheet = cx.debug_bounds("peek-sheet").expect("the sheet");
    assert!(
        near(sheet.size.width, dr_view_peek::SHEET_MIN_WIDTH),
        "the sheet at its floor: {sheet:?}"
    );
    let r = row(cx).expect("drawn");
    assert!(
        r.row.left() >= r.slip.left() + px(SLIP_PAD - 0.5)
            && r.row.right() <= r.slip.right() - px(SLIP_PAD - 0.5),
        "the row inside the slip's padding: {:?} in {:?}",
        r.row,
        r.slip
    );
    assert!(
        near(r.row.left() - r.slip.left(), SLIP_PAD),
        "the gutters gave way on the narrow slip: {:?} in {:?}",
        r.row,
        r.slip
    );
    assert!(
        r.key.size.width >= px(KEY_LEAST - 0.5) && r.key.size.width < px(KEY_WIDTH),
        "the key gave way, not under its least: {:?}",
        r.key
    );
    assert!(
        r.value.size.width > r.key.size.width * 2.0,
        "the value has the room: {:?} beside {:?}",
        r.value,
        r.key
    );
    assert!(
        r.value.size.height < px(ONE_LINE),
        "「{VALUE}」 on one line: {:?}",
        r.value
    );
}
