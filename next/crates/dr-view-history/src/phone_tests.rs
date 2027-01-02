//! The phone's page under a finger, over dr-testkit's tiny project.
use super::{
    EntryHistoryDialog, HistoryEvent, api, phone,
    tests::{call, setup},
};
use dr_i18n::{Locale, Platform};
use dr_workspace::{Actor, Workspace};
use gpui::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, PlatformInput, Point,
    Render, Styled as _, TestAppContext, TouchEvent, TouchId, TouchPhase, VisualTestContext,
    Window, div, point, px, size,
};
use serde_json::json;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

const W: f32 = 393.0;
const H: f32 = 852.0;

struct Host(Entity<EntryHistoryDialog>);
impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone())
    }
}

/// The page on `target`, and what it says to the shell.
fn open<'a>(
    cx: &'a mut TestAppContext,
    ws: &Workspace,
    target: &api::EntryIn,
) -> (
    Entity<EntryHistoryDialog>,
    Rc<RefCell<Vec<HistoryEvent>>>,
    &'a mut VisualTestContext,
) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        cx.set_global(dr_ui::theme::ThemeSettings {
            phone: true,
            reduce_motion: Some(true),
            ..Default::default()
        });
    });
    let (ws, target) = (ws.clone(), target.clone());
    let said = Rc::new(RefCell::new(Vec::new()));
    let heard = said.clone();
    let (host, cx) = cx.add_window_view(move |_, cx| {
        let page = cx.new(|cx| {
            EntryHistoryDialog::new(ws, target, "Entry".into(), Locale::ZhCn, Platform::Mac, cx)
        });
        cx.subscribe(&page, move |_, _, e: &HistoryEvent, _| {
            heard.borrow_mut().push(e.clone())
        })
        .detach();
        Host(page)
    });
    cx.simulate_resize(size(px(W), px(H)));
    let page = host.read_with(cx, |h, _| h.0.clone());
    (page, said, cx)
}

fn pump(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|w, cx| {
        w.simulate_next_frame(cx);
        w.draw(cx).clear(cx);
    });
}

fn until(
    page: &Entity<EntryHistoryDialog>,
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&EntryHistoryDialog) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        pump(cx);
        if page.read_with(cx, |d, _| done(d)) {
            pump(cx);
            return;
        }
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(3));
    }
}

fn touch(cx: &mut VisualTestContext, phase: TouchPhase, at: Point<gpui::Pixels>) {
    cx.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::Touch(TouchEvent {
                id: TouchId(1),
                phase,
                position: at,
                ..Default::default()
            }),
            cx,
        );
    });
    pump(cx);
}

fn tap(cx: &mut VisualTestContext, selector: &'static str) {
    let at = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("no {selector}"))
        .center();
    touch(cx, TouchPhase::Started, at);
    touch(cx, TouchPhase::Ended, at);
}

/// The middle of tick `i` of `n`.
fn tick(cx: &mut VisualTestContext, i: usize, n: usize) -> Point<gpui::Pixels> {
    let row = cx.debug_bounds("entry-history-ticks").expect("the ticks");
    let strip = crate::strip::Strip::new(n, f32::from(row.size.width), 0.0);
    point(
        row.left() + px(strip.x(i) + strip.tick_width() / 2.0),
        row.top() + px(24.0),
    )
}

fn write(ws: &Workspace, target: &api::EntryIn, text: &str) {
    call(
        ws,
        "module.set_prose",
        json!({"book":target.book,"owner":target.entry,"module":"mod-prose","paragraphs":[{"text":text}]}),
    );
}

fn read(ws: &Workspace, target: &api::EntryIn) -> String {
    call(
        ws,
        "module.read_prose",
        json!({"book":target.book,"owner":target.entry,"module":"mod-prose"}),
    )["paragraphs"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// `n` snapshots, each with a text of its own; their ids, oldest first.
fn snapshots(ws: &Workspace, target: &api::EntryIn, n: usize) -> Vec<String> {
    (0..n)
        .map(|i| {
            write(ws, target, &text_of(i));
            std::thread::sleep(Duration::from_millis(2));
            ws.run::<api::Create>(&Actor::User, target.clone())
                .unwrap()
                .output
                .id
        })
        .collect()
}

fn text_of(i: usize) -> String {
    format!("Version {i}: {}", vec!["word"; i + 1].join(" "))
}

fn shows(page: &Entity<EntryHistoryDialog>, cx: &mut VisualTestContext) -> String {
    page.read_with(cx, |d, cx| d.shown_text(cx).unwrap_or_default())
        .trim()
        .to_owned()
}

#[gpui::test]
fn the_paper_follows_the_finger_tick_by_tick(cx: &mut TestAppContext) {
    let (_dir, ws, target) = setup();
    let ids = snapshots(&ws, &target, 7);
    let (page, _, cx) = open(cx, &ws, &target);
    until(&page, cx, "the newest", |d| {
        d.shown() == Some(ids[6].as_str())
    });
    assert_eq!(shows(&page, cx), text_of(6));

    // A finger down on a tick, then slid over the others, without lifting.
    let at = tick(cx, 5, 7);
    touch(cx, TouchPhase::Started, at);
    for i in [5, 4, 3, 2, 1, 0, 1, 2] {
        let at = tick(cx, i, 7);
        touch(cx, TouchPhase::Moved, at);
        assert_eq!(
            page.read_with(cx, |d, _| d.chosen().map(str::to_owned)),
            Some(ids[i].clone())
        );
        until(&page, cx, "the version under the finger", |d| {
            d.shown() == Some(ids[i].as_str())
        });
        assert_eq!(shows(&page, cx), text_of(i));
    }
    // Nothing of a version is read whole for restoring while it slides.
    assert!(page.read_with(cx, |d, _| d.preview.is_none()));
    let at = tick(cx, 2, 7);
    touch(cx, TouchPhase::Ended, at);
    until(&page, cx, "the whole of the one it rests on", |d| {
        d.preview.as_ref().is_some_and(|p| p.point.id == ids[2])
    });
    ws.close();
}

#[gpui::test]
fn the_last_ready_version_stays_until_the_next_is_read(cx: &mut TestAppContext) {
    let (_dir, ws, target) = setup();
    let ids = snapshots(&ws, &target, 20);
    let (page, _, cx) = open(cx, &ws, &target);
    until(&page, cx, "the newest", |d| {
        d.shown() == Some(ids[19].as_str())
    });
    until(&page, cx, "its neighbours", |d| {
        !d.phone.as_ref().unwrap().is_reading()
    });
    // Reading takes a while now; the finger goes far from what is ready.
    page.update(cx, |d, _| {
        d.phone.as_mut().unwrap().slow = Duration::from_secs(5)
    });
    let at = tick(cx, 1, 20);
    touch(cx, TouchPhase::Started, at);
    for _ in 0..5 {
        pump(cx);
    }
    assert_eq!(
        page.read_with(cx, |d, _| d.chosen().map(str::to_owned)),
        Some(ids[1].clone())
    );
    let kept = shows(&page, cx);
    assert!(kept.starts_with("Version 1") && kept.len() > 12, "{kept}");
    // What it shows is a version that was ready, whole.
    let shown = page
        .read_with(cx, |d, _| d.shown().map(str::to_owned))
        .unwrap();
    let i = ids.iter().position(|id| *id == shown).unwrap();
    assert!(i > 1);
    assert_eq!(kept, text_of(i));
    // Not to be restored while the paper is another's.
    page.update(cx, |d, cx| d.ask(cx));
    assert!(!page.read_with(cx, |d, _| d.confirming));
    page.update(cx, |d, _| d.phone.as_mut().unwrap().slow = Duration::ZERO);
    cx.executor().advance_clock(Duration::from_secs(5));
    until(&page, cx, "the one under the finger", |d| {
        d.shown() == Some(ids[1].as_str())
    });
    assert_eq!(shows(&page, cx), text_of(1));
    let at = tick(cx, 1, 20);
    touch(cx, TouchPhase::Ended, at);
    ws.close();
}

#[gpui::test]
fn restoring_asks_first_and_writes_what_the_dialog_writes(cx: &mut TestAppContext) {
    let (_dir, ws, target) = setup();
    let ids = snapshots(&ws, &target, 3);
    write(&ws, &target, "Written since");
    let (page, said, cx) = open(cx, &ws, &target);
    until(&page, cx, "the newest", |d| {
        d.shown() == Some(ids[2].as_str())
    });
    let at = tick(cx, 0, 3);
    touch(cx, TouchPhase::Started, at);
    touch(cx, TouchPhase::Ended, at);
    until(&page, cx, "the oldest", |d| {
        d.shown() == Some(ids[0].as_str())
    });

    tap(cx, "entry-history-restore");
    until(&page, cx, "the question, and what it needs", |d| {
        d.confirming && d.preview.is_some()
    });
    assert_eq!(read(&ws, &target), "Written since");
    tap(cx, "entry-history-cancel");
    assert!(!page.read_with(cx, |d, _| d.confirming));
    assert_eq!(read(&ws, &target), "Written since");
    assert!(said.borrow().is_empty());

    tap(cx, "entry-history-restore");
    until(&page, cx, "the question again", |d| {
        d.confirming && d.preview.is_some()
    });
    tap(cx, "entry-history-confirm");
    until(&page, cx, "the restore", |d| d.restored);
    assert_eq!(read(&ws, &target), text_of(0));
    assert_eq!(
        *said.borrow(),
        [
            HistoryEvent::Restored {
                doc: format!("entry:{}", target.entry)
            },
            HistoryEvent::Close
        ]
    );
    // What was there is a snapshot of its own, as after the dialog's.
    let points = ws
        .run::<api::List>(&Actor::User, target.clone())
        .unwrap()
        .output;
    assert_eq!(points.len(), 4);
    let kept = points.iter().find(|p| !ids.contains(&p.id)).unwrap();
    let whole = ws
        .run::<api::Preview>(
            &Actor::User,
            api::PointIn {
                target: target.clone(),
                point: kept.id.clone(),
            },
        )
        .unwrap()
        .output;
    assert!(
        whole
            .bodies
            .iter()
            .any(|b| b.text.contains("Written since"))
    );
    ws.close();
}

#[gpui::test]
fn a_refused_restore_says_so_and_asks_anew(cx: &mut TestAppContext) {
    let (_dir, ws, target) = setup();
    let ids = snapshots(&ws, &target, 2);
    let (page, said, cx) = open(cx, &ws, &target);
    until(&page, cx, "the whole of the newest", |d| {
        d.preview.as_ref().is_some_and(|p| p.point.id == ids[1])
    });
    tap(cx, "entry-history-restore");
    // Another device's writing arrives between the question and the answer.
    write(&ws, &target, "Arrived meanwhile");
    tap(cx, "entry-history-confirm");
    until(&page, cx, "the refusal", |d| d.error.is_some());
    assert_eq!(read(&ws, &target), "Arrived meanwhile");
    assert!(cx.debug_bounds("entry-history-error").is_some());
    assert!(!page.read_with(cx, |d, _| d.confirming));
    assert!(said.borrow().is_empty());
    // Asked again, it is asked about what is there now.
    tap(cx, "entry-history-restore");
    until(&page, cx, "what it needs, afresh", |d| {
        d.confirming && d.preview.is_some()
    });
    tap(cx, "entry-history-confirm");
    until(&page, cx, "the restore", |d| d.restored);
    assert_eq!(read(&ws, &target), text_of(1));
    ws.close();
}

/// X-r4c-8: from 统计 it opens as its document's history, and was cut to a
/// strip under the status bar that nothing put away.
#[gpui::test]
fn opened_by_its_document_it_is_a_whole_page_too(cx: &mut TestAppContext) {
    struct Host(Entity<crate::HistoryDialog>);
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.0.clone())
        }
    }
    let (_dir, ws, target) = setup();
    ws.run::<api::Create>(&Actor::User, target.clone()).unwrap();
    cx.executor().allow_parking();
    cx.update(|cx| {
        cx.set_global(dr_ui::theme::ThemeSettings {
            phone: true,
            reduce_motion: Some(true),
            ..Default::default()
        });
    });
    let (lib, doc) = (ws.clone(), format!("body:{}/mod-prose", target.entry));
    let (_, cx) = cx.add_window_view(move |_, cx| {
        Host(cx.new(|cx| {
            crate::HistoryDialog::new(Some(lib), doc, "Entry", Locale::ZhCn, Platform::Mac, cx)
        }))
    });
    cx.simulate_resize(size(px(W), px(H)));
    let start = Instant::now();
    while cx.debug_bounds("entry-history-paper").is_none() {
        assert!(start.elapsed() < Duration::from_secs(20), "no page");
        pump(cx);
        std::thread::sleep(Duration::from_millis(5));
    }
    pump(cx);
    let paper = cx.debug_bounds("entry-history-paper").unwrap();
    let foot = cx.debug_bounds("entry-history-foot").unwrap();
    assert!(f32::from(paper.size.height) > H / 2.0, "{paper:?}");
    assert!(f32::from(foot.bottom()) > H - 60.0, "{foot:?}");
    ws.close();
}

#[gpui::test]
fn an_entry_without_snapshots_says_so_and_one_can_be_saved(cx: &mut TestAppContext) {
    let (_dir, ws, target) = setup();
    let (page, _, cx) = open(cx, &ws, &target);
    until(&page, cx, "the empty list", |d| {
        !d.busy && d.points().is_some_and(<[_]>::is_empty)
    });
    assert!(cx.debug_bounds("entry-history-empty").is_some());
    assert!(cx.debug_bounds("entry-history-ticks").is_none());
    assert!(cx.debug_bounds("entry-history-restore").is_none());
    tap(cx, "entry-history-save");
    until(&page, cx, "the one saved", |d| {
        d.points().is_some_and(|p| p.len() == 1) && d.shown().is_some()
    });
    assert!(cx.debug_bounds("entry-history-empty").is_none());
    assert!(cx.debug_bounds("entry-history-ticks").is_some());
    // The next one saved is the one it goes to.
    let before = page.read_with(cx, |d, _| d.chosen().map(str::to_owned));
    write(&ws, &target, "Another");
    tap(cx, "entry-history-save");
    until(&page, cx, "the second", |d| {
        !d.busy
            && d.points().is_some_and(|p| p.len() == 2)
            && d.shown() == d.chosen()
            && d.chosen().map(str::to_owned) != before
    });
    assert_eq!(shows(&page, cx), "Another");
    ws.close();
}

#[gpui::test]
fn the_page_goes_when_it_is_put_away_and_not_before_a_save_is_done(cx: &mut TestAppContext) {
    let (_dir, ws, target) = setup();
    let (page, said, cx) = open(cx, &ws, &target);
    until(&page, cx, "the empty list", |d| !d.busy);
    tap(cx, "entry-history-page-back");
    pump(cx);
    assert_eq!(said.borrow().as_slice(), [HistoryEvent::Close]);

    // A keyboard's Esc does as the system's Back (X-r4c-8).
    let (page, said, cx) = open(cx, &ws, &target);
    until(&page, cx, "the empty list", |d| !d.busy);
    page.update_in(cx, |d, window, cx| window.focus(&d.focus, cx));
    pump(cx);
    cx.simulate_keystrokes("escape");
    pump(cx);
    assert_eq!(said.borrow().as_slice(), [HistoryEvent::Close]);

    // Put away while a snapshot is being saved: it goes once that is done.
    let (page, said, cx) = open(cx, &ws, &target);
    until(&page, cx, "the empty list", |d| !d.busy);
    page.update(cx, |d, cx| {
        d.save(cx);
        d.close(cx);
    });
    assert!(said.borrow().is_empty());
    let deadline = Instant::now() + Duration::from_secs(20);
    while said.borrow().is_empty() {
        assert!(Instant::now() < deadline, "the page never goes");
        pump(cx);
    }
    let points = ws.run::<api::List>(&Actor::User, target.clone()).unwrap();
    assert_eq!(points.output.len(), 1);
    ws.close();
}

#[gpui::test]
fn an_entry_without_prose_shows_its_fields(cx: &mut TestAppContext) {
    let (_dir, ws, target) = setup();
    call(
        &ws,
        "entry_template.put",
        json!({"book":target.book,"template":{"id":"tpl-place","name":"Place","modules":[
            {"id":"mod-facts","kind":"fields","name":"Facts","config":{"defs":[
                {"id":"where","name":"Where","field_type":"text"}
            ]}}
        ]}}),
    );
    let entry = call(
        &ws,
        "entry.create",
        json!({"book":target.book,"title":"Harbour","template":"tpl-place"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let bare = api::EntryIn {
        book: target.book.clone(),
        entry,
    };
    let mut ids = Vec::new();
    for place in ["North", "South"] {
        call(
            &ws,
            "module.set_field",
            json!({"book":bare.book,"entry":bare.entry,"module":"mod-facts","field":"where","value":place}),
        );
        std::thread::sleep(Duration::from_millis(2));
        let point = ws
            .run::<api::Create>(&Actor::User, bare.clone())
            .unwrap()
            .output;
        assert!(point.bodies.is_empty());
        ids.push(point.id);
    }
    let (page, _, cx) = open(cx, &ws, &bare);
    for (i, place) in [(1, "South"), (0, "North")] {
        let at = tick(cx, i, 2);
        touch(cx, TouchPhase::Started, at);
        touch(cx, TouchPhase::Ended, at);
        until(&page, cx, "its fields as they were", |d| {
            d.shown() == Some(ids[i].as_str()) && d.preview.is_some()
        });
        assert!(cx.debug_bounds("entry-history-title").is_some());
        assert!(cx.debug_bounds("entry-history-facts").is_some());
        let (listed, drawn) = page.read_with(cx, |d, _| {
            (
                super::preview_entries(d.preview.as_ref().unwrap(), &d.strings),
                d.phone.as_ref().unwrap().facts(),
            )
        });
        assert_eq!(drawn.as_ref(), Some(&listed), "as the dialog lists them");
        assert!(listed.contains(&("Where".into(), super::PreviewValue::Text(place.into()))));
    }
    ws.close();
}

/// Reading a version off the main thread is all that a slide waits for.
#[test]
fn what_is_read_is_the_text_as_the_dialog_reads_it() {
    let (_dir, ws, target) = setup();
    snapshots(&ws, &target, 4);
    let points = ws
        .run::<api::List>(&Actor::User, target.clone())
        .unwrap()
        .output;
    let mut reader = phone::Reader::default();
    // Back and forth over one copy.
    for i in [0, 3, 1, 2, 0] {
        let (words, text) = reader.text(&ws, &target, &points[i]);
        let whole = ws
            .run::<api::Preview>(
                &Actor::User,
                api::PointIn {
                    target: target.clone(),
                    point: points[i].id.clone(),
                },
            )
            .unwrap()
            .output;
        let said: String = whole.bodies.iter().map(|b| b.text.clone()).collect();
        assert_eq!(text.trim_end(), said.trim_end());
        assert_eq!(words, dr_text::count_words(&said));
    }
    // One saved since the copy was made is read all the same.
    write(&ws, &target, "Later");
    let later = ws
        .run::<api::Create>(&Actor::User, target.clone())
        .unwrap()
        .output;
    assert_eq!(reader.text(&ws, &target, &later).1.trim_end(), "Later");
    ws.close();
}

#[gpui::test]
fn an_old_version_has_the_table_and_the_picture_it_had(cx: &mut TestAppContext) {
    use dr_doc::prose::EmbedKind;
    use dr_model::{id::EmbedId, pos::PosKey};
    let dir = tempfile::tempdir().unwrap();
    let store = dr_store::Library::open(dir.path(), dr_workspace::library_options("test")).unwrap();
    // The showcase's first book has a picture in its first chapter.
    let mut seed = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Showcase,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    seed.books.truncate(1);
    let body = seed.books[0]
        .prose
        .iter_mut()
        .find(|p| !p.view().embed_refs().is_empty())
        .expect("a chapter with a picture");
    let entry = body.doc_id().to_string();
    let entry = entry.split(['/', ':']).nth(1).unwrap().to_owned();
    let (made, _) = body.edit_at(dr_model::Origin::Import, None, |t| {
        let w = t.insert_embed(0, &EmbedId::parse("table-1").unwrap(), &EmbedKind::Table)?;
        w.add_col("c0", &PosKey::first())?;
        w.add_row("r0", &PosKey::first())?;
        w.set_cell("r0", "c0", "Tide")
    });
    made.unwrap();
    let target = api::EntryIn {
        book: seed.books[0].book_id().to_string(),
        entry,
    };
    seed.write_to(&store).unwrap();
    seed.write_files_to(&store).unwrap();
    store.close().unwrap();
    let ws = Workspace::open_dir(dir.path(), "test").unwrap();
    ws.run::<api::Create>(&Actor::User, target.clone()).unwrap();
    // Neither is there now.
    write(&ws, &target, "Plain");
    std::thread::sleep(Duration::from_millis(2));
    ws.run::<api::Create>(&Actor::User, target.clone()).unwrap();

    let (page, _, cx) = open(cx, &ws, &target);
    until(&page, cx, "as it is now", |d| d.shown().is_some());
    assert!(cx.debug_bounds("entry-history-table").is_none());
    assert!(cx.debug_bounds("entry-history-picture").is_none());
    let n = page.read_with(cx, |d, _| d.points().unwrap().len());
    let at = tick(cx, n - 2, n);
    touch(cx, TouchPhase::Started, at);
    touch(cx, TouchPhase::Ended, at);
    until(&page, cx, "as it was", |d| d.shown() == d.chosen());
    let table = cx.debug_bounds("entry-history-table").expect("its table");
    let picture = cx
        .debug_bounds("entry-history-picture")
        .expect("its picture");
    for b in [table, picture] {
        assert!(f32::from(b.size.height) > 20.0, "{b:?}");
    }
    // It keeps the size it has on the paper: 64 of 100 by default, centred.
    let share = f32::from(picture.size.width) / f32::from(table.size.width);
    assert!((share - 0.64).abs() < 0.01, "{share}");
    assert!((f32::from(picture.center().x) - W / 2.0).abs() < 1.0);
    // And its shape, with nothing blank above and below it.
    let shape = f32::from(picture.size.width) / f32::from(picture.size.height);
    assert!((shape - 1.5).abs() < 0.02, "{shape}");
    ws.close();
}
