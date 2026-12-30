//! The phone's timeline (docs/rust-rewrite/phone.md) under a finger, over
//! dr-testkit's tiny seed: across the drawer at its half and down the filled
//! one, the same cards at the same places of the story; a tap opens a card,
//! a hold takes it, a pan scrolls.
//!
//! On GPUI's test platform, with raw touches its own recognizer reads.

use std::rc::Rc;
use std::time::{Duration, Instant};

use dr_shell::{
    Services, SettingsFile, ShellInfo, Workspace, book::Book, pages::BottomHost,
    workspace::FillPlace,
};
use dr_view_timeline::v3::{Run, Timeline, model};
use dr_workspace::{Actor, Workspace as Library};
use gpui::{
    Bounds, Context, Entity, GestureTuning, PinchEvent, Pixels, PlatformInput, Point, Render,
    TestAppContext, TouchEvent, TouchId, TouchPhase, VisualTestContext, Window, div, point,
    prelude::*, px, size,
};
use serde_json::{Value, json};

const W: f32 = 393.0;
const H: f32 = 852.0;
/// How high the drawer stands, at its half and filled.
const HALF: f32 = 380.0;
const FILLED: f32 = 720.0;

fn call(lib: &Library, name: &str, input: Value) -> Value {
    lib.call(&Actor::User, name, input).unwrap()["output"].clone()
}

/// The drawer at the window's foot.
fn touch_event(phase: TouchPhase, position: Point<Pixels>) -> PlatformInput {
    PlatformInput::Touch(TouchEvent {
        id: TouchId(1),
        phase,
        position,
        ..Default::default()
    })
}

struct Host {
    timeline: Entity<Timeline>,
    height: f32,
}
impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_end()
            // Under everything, as in the shell's root.
            .child(dr_ui::touch::lifts())
            .child(
                div()
                    .w_full()
                    .h(px(self.height))
                    .child(self.timeline.clone()),
            )
    }
}

/// A phone's drawer with the tiny seed's timeline: its lanes, and the first
/// lane's first three entries put where a phone shows them.
struct Phone<'a> {
    _dir: tempfile::TempDir,
    lib: Library,
    book: String,
    ws: Entity<Workspace>,
    host: Entity<Host>,
    timeline: Entity<Timeline>,
    view: String,
    lanes: Vec<String>,
    /// On the first lane, at 1, 8 and 40 of the scale.
    cards: Vec<String>,
    cx: &'a mut VisualTestContext,
}

impl<'a> Phone<'a> {
    fn open(cx: &'a mut TestAppContext) -> Phone<'a> {
        let dir = tempfile::tempdir().unwrap();
        let store = dr_store::Library::open(dir.path(), dr_workspace::library_options("0.2.0-dev"))
            .unwrap();
        let made = dr_testkit::seed::generate_v3(
            dr_testkit::seed::Preset::Tiny,
            dr_testkit::seed::DEFAULT_SEED,
        )
        .unwrap();
        let id = made.books[0].book_id().to_string();
        made.write_to(&store).unwrap();
        store.close().unwrap();
        let lib = Library::open_dir(dir.path(), "0.2.0-dev").unwrap();

        // Every card off the view, then three on its first lane.
        let views = call(&lib, "timeline_view.list", json!({"book": id}));
        let view = views[0]["id"].as_str().unwrap().to_owned();
        let lanes: Vec<String> = views[0]["lanes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|lane| lane.as_str().unwrap().to_owned())
            .collect();
        assert!(lanes.len() >= 2, "the tiny seed has two lanes");
        let book = Book::load(&lib, &id).unwrap();
        let v3 = book.v3().unwrap();
        let shown = v3.timeline_views.iter().find(|v| v.id == view).unwrap();
        for lane in model::lanes(v3, shown) {
            for clip in &lane.clips {
                call(
                    &lib,
                    "timeline_view.remove",
                    json!({"book": id, "view": view, "entry": clip.entry, "lane": lane.id}),
                );
            }
        }
        let mut cards = Vec::new();
        for body in &v3.manuscript {
            if !cards.contains(&body.entry) && !lanes.contains(&body.entry) {
                cards.push(body.entry.clone());
            }
        }
        cards.truncate(3);
        assert_eq!(cards.len(), 3, "the tiny seed has three chapters");
        for (card, at) in cards.iter().zip([1.0, 8.0, 40.0]) {
            call(
                &lib,
                "timeline_view.place",
                json!({"book": id, "view": view, "entry": card, "lane": lanes[0], "at": at}),
            );
        }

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
                    book: Some(id.clone()),
                    ..Services::default()
                },
                SettingsFile::in_memory(),
                cx,
            );
            dr_ui::touch::set_phone(true, cx);
        });
        let slot = Rc::new(std::cell::RefCell::new(None));
        let made = slot.clone();
        let (host, cx) = cx.add_window_view(|window, cx| {
            let ws = cx.new(|cx| Workspace::new(window, cx));
            *made.borrow_mut() = Some(ws.clone());
            let host = BottomHost {
                workspace: ws.downgrade(),
                library: Some(lib.clone()),
                book_id: id.clone(),
                book: Rc::new(Book::load(&lib, &id).unwrap()),
            };
            Host {
                timeline: cx.new(|_| Timeline::new(&host)),
                height: HALF,
            }
        });
        cx.simulate_resize(size(px(W), px(H)));
        let ws = slot.borrow().clone().unwrap();
        let timeline = host.read_with(cx, |host, _| host.timeline.clone());
        let mut phone = Phone {
            _dir: dir,
            lib,
            book: id,
            ws,
            host,
            timeline,
            view,
            lanes,
            cards,
            cx,
        };
        phone.frame();
        phone.wait("the shell to read the book", |phone| {
            phone.ws.read_with(phone.cx, |ws, _| ws.book.v3().is_some())
        });
        phone
    }

    fn frame(&mut self) {
        self.cx.run_until_parked();
        self.cx.update(|window, cx| window.draw(cx).clear(cx));
        self.cx.run_until_parked();
    }

    fn wait(&mut self, what: &str, done: impl Fn(&mut Phone) -> bool) {
        let until = Instant::now() + Duration::from_secs(15);
        loop {
            self.frame();
            if done(self) {
                break;
            }
            assert!(Instant::now() < until, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// The timeline reads the book again (as the shell's refresh does).
    fn reload(&mut self) {
        let host = BottomHost {
            workspace: self.ws.downgrade(),
            library: Some(self.lib.clone()),
            book_id: self.book.clone(),
            book: Rc::new(Book::load(&self.lib, &self.book).unwrap()),
        };
        self.timeline.update(self.cx, |t, cx| t.refresh(&host, cx));
        self.frame();
        self.frame();
    }

    fn fill(&mut self, on: bool) {
        self.ws.update(self.cx, |ws, cx| {
            if on {
                assert!(ws.enter_fill_with_motion(FillPlace::Bottom, true, cx));
            } else {
                assert!(ws.exit_fill_with_motion(true, cx));
            }
        });
        let height = if on { FILLED } else { HALF };
        self.host.update(self.cx, |host, cx| {
            host.height = height;
            cx.notify();
        });
        self.frame();
        self.frame();
    }

    fn seen(&mut self, selector: String) -> Option<Bounds<Pixels>> {
        self.frame();
        self.cx.debug_bounds(Box::leak(selector.into_boxed_str()))
    }

    fn bounds(&mut self, selector: String) -> Bounds<Pixels> {
        self.seen(selector.clone())
            .unwrap_or_else(|| panic!("{selector} is drawn"))
    }

    /// Card `card` on lane `lane`.
    fn card(&mut self, card: usize, lane: usize) -> Option<Bounds<Pixels>> {
        self.seen(format!("v3-clip-{}-{}", self.lanes[lane], self.cards[card]))
    }

    fn at_card(&mut self, card: usize, lane: usize) -> Point<Pixels> {
        self.card(card, lane).expect("the card is drawn").center()
    }

    fn unit(&mut self) -> f32 {
        self.timeline.read_with(self.cx, |t, _| t.active().unit())
    }

    /// Where the library has card `card`, and the lanes it hangs on.
    fn stored(&self, card: usize) -> (Option<f64>, Vec<usize>) {
        let book = Book::load(&self.lib, &self.book).unwrap();
        let v3 = book.v3().unwrap();
        let view = v3
            .timeline_views
            .iter()
            .find(|v| v.id == self.view)
            .unwrap();
        let at = view
            .placements
            .iter()
            .find(|p| p.entry == self.cards[card])
            .map(|p| p.at);
        let lanes = (0..self.lanes.len())
            .filter(|&lane| {
                v3.memberships
                    .iter()
                    .any(|m| m.host == self.lanes[lane] && m.member == self.cards[card])
            })
            .collect();
        (at, lanes)
    }

    fn touch(&mut self, phase: TouchPhase, at: Point<Pixels>) {
        self.cx
            .update(|window, cx| window.dispatch_event(touch_event(phase, at), cx));
        self.frame();
    }

    fn tap(&mut self, at: Point<Pixels>) {
        self.touch(TouchPhase::Started, at);
        self.touch(TouchPhase::Ended, at);
    }

    /// Two taps, a frame drawn between them. A machine that took longer than
    /// GPUI waits for the second one made them two single taps: what they
    /// opened is put away, and they are made again.
    fn two_taps(&mut self, at: Point<Pixels>) {
        let within = GestureTuning::default().multi_tap_interval;
        for _ in 0..20 {
            self.touch(TouchPhase::Started, at);
            let since = Instant::now();
            self.touch(TouchPhase::Ended, at);
            self.cx.update(|window, cx| {
                window.dispatch_event(touch_event(TouchPhase::Started, at), cx);
                window.dispatch_event(touch_event(TouchPhase::Ended, at), cx);
            });
            let quick = since.elapsed() < within;
            self.frame();
            if quick {
                return;
            }
            std::thread::sleep(within);
            if self.sheet_open() {
                self.tap(point(px(10.0), px(5.0)));
            }
        }
        panic!("this machine never made two taps within {within:?}");
    }

    /// A finger from `from`, by `by`, lifted while it moves. GPUI takes a
    /// pan's speed from when its moves arrive and draws the window after every
    /// update: they come in one, or a slow machine sees a finger that stopped.
    fn flick(&mut self, from: Point<Pixels>, by: (f32, f32)) {
        self.touch(TouchPhase::Started, from);
        let at = |i: i32| from + point(px(by.0), px(by.1)) * (i as f32 / 6.0);
        self.cx.update(|window, cx| {
            for i in 1..=6 {
                let since = Instant::now();
                while since.elapsed() < Duration::from_millis(8) {
                    std::hint::spin_loop();
                }
                window.dispatch_event(touch_event(TouchPhase::Moved, at(i)), cx);
            }
            window.dispatch_event(touch_event(TouchPhase::Ended, at(6)), cx);
        });
        self.frame();
    }

    /// A finger from `from`, by `by`, lifted, and what it coasts for ended.
    fn swipe(&mut self, from: Point<Pixels>, by: (f32, f32)) {
        self.touch(TouchPhase::Started, from);
        for i in 1..=8 {
            let t = i as f32 / 8.0;
            let to = from + point(px(by.0 * t), px(by.1 * t));
            self.touch(TouchPhase::Moved, to);
        }
        self.touch(TouchPhase::Ended, from + point(px(by.0), px(by.1)));
        self.cx.update(dr_ui::touch::stop_coasting);
        self.frame();
    }

    /// Two fingers whose middle goes from `from` to `to`, what is between
    /// them getting `times` as large.
    fn pinch(&mut self, from: Point<Pixels>, to: Point<Pixels>, times: f32) {
        let send = |phone: &mut Phone, phase, position, delta| {
            phone.cx.update(|window, cx| {
                window.dispatch_event(
                    PlatformInput::Pinch(PinchEvent {
                        position,
                        delta,
                        phase,
                        ..Default::default()
                    }),
                    cx,
                );
            });
            phone.frame();
        };
        send(self, TouchPhase::Started, from, 0.0);
        for i in 1..=8 {
            let at = from + (to - from) * (i as f32 / 8.0);
            send(self, TouchPhase::Moved, at, times.powf(1.0 / 8.0) - 1.0);
        }
        send(self, TouchPhase::Ended, to, 0.0);
    }

    /// A finger down on `from` until it is held there.
    fn hold(&mut self, from: Point<Pixels>) {
        self.touch(TouchPhase::Started, from);
        self.cx.executor().advance_clock(Duration::from_millis(600));
        self.frame();
    }

    /// Held on `from`, carried by `by` and let go.
    fn carry(&mut self, from: Point<Pixels>, by: (f32, f32)) {
        self.hold(from);
        for i in 1..=4 {
            let t = i as f32 / 4.0;
            let to = from + point(px(by.0 * t), px(by.1 * t));
            self.touch(TouchPhase::Moved, to);
        }
        self.touch(TouchPhase::Ended, from + point(px(by.0), px(by.1)));
    }

    fn lane_middle(&mut self, lane: usize) -> Point<Pixels> {
        self.bounds(format!("v3-lane-row-{}", self.lanes[lane]))
            .center()
    }
}

/// The drawer at its half has a lane a row with its name at the left;
/// filled, a lane a column with its name over it, and the same card as far
/// down the story as it was along it.
#[gpui::test]
fn filled_the_story_runs_down_and_the_lanes_stand_side_by_side(cx: &mut TestAppContext) {
    let mut phone = Phone::open(cx);
    let (lanes, step) = (phone.lanes.clone(), 7.0 * phone.unit());
    let name =
        |phone: &mut Phone, lane: usize| phone.bounds(format!("v3-lane-row-{}", lanes[lane]));

    let (first, second) = (name(&mut phone, 0), name(&mut phone, 1));
    assert_eq!(first.left(), second.left());
    assert_eq!(second.top(), first.bottom(), "a lane is a row");
    assert_eq!(f32::from(first.size.width), 96.0);
    let (a, b) = (phone.card(0, 0).unwrap(), phone.card(1, 0).unwrap());
    assert_eq!(a.top(), b.top());
    assert!((f32::from(b.left() - a.left()) - step).abs() < 1.0);
    assert!(a.left() >= first.right() && a.top() > first.top());

    phone.fill(true);
    let sheet_unit = phone.unit();
    let (first, second) = (name(&mut phone, 0), name(&mut phone, 1));
    assert_eq!(first.top(), second.top());
    assert_eq!(second.left(), first.right(), "a lane is a column");
    assert!(first.left() >= px(50.0), "the pins stand left of them");
    let (a, b) = (phone.card(0, 0).unwrap(), phone.card(1, 0).unwrap());
    assert_eq!(a.left(), b.left());
    assert!((f32::from(b.top() - a.top()) - 7.0 * sheet_unit).abs() < 1.0);
    assert!(a.top() >= first.bottom());
    assert!(a.left() >= first.left() && a.right() <= first.right());

    phone.fill(false);
    let b = phone.card(1, 0).unwrap();
    assert!((f32::from(b.top()) - f32::from(phone.card(0, 0).unwrap().top())).abs() < 1.0);
}

/// Scrolled into the story, the drawer goes on from the same place of it
/// when it fills, and back.
#[gpui::test]
fn the_filled_timeline_goes_on_from_where_the_half_was(cx: &mut TestAppContext) {
    let mut phone = Phone::open(cx);
    let over = phone.lane_middle(1) + point(px(200.0), px(0.0));
    phone.swipe(over, (-150.0, 0.0));
    let names = phone.lane_middle(0);
    let shown = |phone: &mut Phone, run: Run| {
        let card = phone.card(1, 0).expect("the second card shows");
        let unit = phone.unit();
        let lane = phone.lanes[0].clone();
        let track = phone.bounds(format!("v3-track-{lane}"));
        match run {
            Run::Across => (f32::from(card.left()) - 96.0) / unit,
            Run::Down => {
                // The columns begin under their names.
                let head = phone.bounds(format!("v3-lane-row-{lane}")).bottom();
                assert!(track.top() < head, "scrolled");
                f32::from(card.top() - head) / unit
            }
        }
    };
    let half = shown(&mut phone, Run::Across);
    assert!(half < 7.0, "the sheet moved with the finger: {half}");
    assert_eq!(phone.lane_middle(0), names, "the names stay");
    phone.fill(true);
    let filled = shown(&mut phone, Run::Down);
    assert!((half - filled).abs() < 0.2, "{half} {filled}");
}

/// Both ways a pan scrolls and takes nothing: along the story, and across
/// the lanes no further than there are any.
#[gpui::test]
fn a_pan_on_a_card_scrolls_and_leaves_it_where_it_is(cx: &mut TestAppContext) {
    let mut phone = Phone::open(cx);
    let before = phone.card(1, 0).unwrap();
    let from = before.center();
    phone.swipe(from, (-60.0, 0.0));
    let after = phone.card(1, 0).unwrap();
    assert!(after.left() < before.left() - px(30.0));
    assert_eq!(after.top(), before.top());

    phone.fill(true);
    let before = phone.card(1, 0).unwrap();
    phone.swipe(before.center(), (0.0, -60.0));
    let after = phone.card(1, 0).unwrap();
    assert!(after.top() < before.top() - px(30.0));
    assert_eq!(after.left(), before.left());
    assert_eq!(phone.stored(1), (Some(8.0), vec![0]));
}

/// What a pan let go at speed still coasts for past the end is not there to
/// see: the next tap counts, and is not taken for stopping it.
#[gpui::test]
fn a_tap_after_a_flick_against_the_end_counts(cx: &mut TestAppContext) {
    let mut phone = Phone::open(cx);
    // Across the lanes: all of them show, so there is an end either way.
    let from = phone.lane_middle(0);
    phone.flick(from, (0.0, 80.0));
    let still = phone.at_card(0, 0);
    // Its first steps may go nowhere, until it is where the finger was
    // foreseen to be.
    for _ in 0..12 {
        std::thread::sleep(Duration::from_millis(8));
        phone.cx.update(|window, cx| window.simulate_next_frame(cx));
        phone.frame();
    }
    let at = phone.at_card(0, 0);
    assert_eq!(at, still, "against the end");
    phone.tap(at);
    assert!(phone.sheet_open(), "the card's own card opened");
}

/// The head stands still while the lanes coast: a tap on it is a tap, and
/// does not only stop them.
#[gpui::test]
fn a_tap_on_the_head_counts_while_the_lanes_coast(cx: &mut TestAppContext) {
    let mut phone = Phone::open(cx);
    let from = phone.lane_middle(1) + point(px(200.0), px(0.0));
    let track = format!("v3-track-{}", phone.lanes[0]);
    let step = |phone: &mut Phone| {
        std::thread::sleep(Duration::from_millis(8));
        phone.cx.update(|window, cx| window.simulate_next_frame(cx));
        phone.frame();
        phone.bounds(track.clone()).left()
    };
    // A machine that stood still between two moves saw no flick in them.
    let mut coasts = false;
    for _ in 0..20 {
        phone.flick(from, (-48.0, 0.0));
        let (first, then) = (step(&mut phone), step(&mut phone));
        coasts = then < first;
        if coasts {
            break;
        }
        phone.cx.update(dr_ui::touch::stop_coasting);
        phone.swipe(from, (150.0, 0.0));
    }
    assert!(coasts, "the lanes coast");
    let plus = phone.bounds("v3-timeline-place".into()).center();
    phone.tap(plus);
    assert!(phone.seen("v3-place-new-pin".into()).is_some());
}

impl Phone<'_> {
    /// Whether an entry's card stands at the foot: a press off it closes it.
    fn sheet_open(&mut self) -> bool {
        self.sheet().is_some()
    }

    /// The first card's own card, at the foot.
    fn sheet(&mut self) -> Option<Bounds<Pixels>> {
        let (lane, card) = (self.lanes[0].clone(), self.cards[0].clone());
        self.seen(format!("v3-clip-hc-{lane}-{card}-sheet-card"))
    }
}

/// A tap opens the entry's card and not the entry, and a finger held on it
/// takes it instead.
#[gpui::test]
fn a_tap_opens_the_card_and_a_hold_does_not(cx: &mut TestAppContext) {
    let mut phone = Phone::open(cx);
    let at = phone.at_card(0, 0);
    phone.tap(at);
    assert!(phone.sheet_open());
    phone.tap(point(px(10.0), px(5.0)));
    assert!(!phone.sheet_open(), "a press off it closes it");

    phone.hold(at);
    assert!(phone.seen("v3-drag-slab".into()).is_some(), "it is taken");
    assert!(!phone.sheet_open());
    phone.touch(TouchPhase::Ended, at);
    assert!(phone.seen("v3-drag-slab".into()).is_none());
    assert!(!phone.sheet_open());
    assert_eq!(phone.stored(0), (Some(1.0), vec![0]), "and put back");
}

/// Held and carried, at the half: along the story it goes to another place
/// of the scale, across the lanes to another lane, leaving the one it was
/// on.
#[gpui::test]
fn a_held_card_goes_to_another_place_and_another_lane(cx: &mut TestAppContext) {
    let mut phone = Phone::open(cx);
    let unit = phone.unit();
    let from = phone.at_card(0, 0);
    let down = f32::from(phone.lane_middle(1).y - phone.lane_middle(0).y);
    phone.carry(from, (5.0 * unit, down + 8.0));
    phone.wait("the card to be put", |phone| phone.stored(0).1 == vec![1]);
    let (at, _) = phone.stored(0);
    assert!((at.unwrap() - 6.0).abs() < 0.05, "{at:?}");
    phone.reload();
    assert!(phone.card(0, 0).is_none() && phone.card(0, 1).is_some());
}

/// Filled the same: down is along the story, sideways across the lanes.
#[gpui::test]
fn filled_a_held_card_goes_down_the_story_and_across_the_lanes(cx: &mut TestAppContext) {
    let mut phone = Phone::open(cx);
    phone.fill(true);
    let unit = phone.unit();
    let from = phone.at_card(0, 0);
    let across = f32::from(phone.lane_middle(1).x - phone.lane_middle(0).x);
    phone.carry(from, (across + 8.0, 5.0 * unit));
    phone.wait("the card to be put", |phone| phone.stored(0).1 == vec![1]);
    let (at, _) = phone.stored(0);
    assert!((at.unwrap() - 6.0).abs() < 0.05, "{at:?}");
}

/// Both ways: carried onto another card, that one makes way under the finger
/// already, and it all stays there when the finger lets go.
#[gpui::test]
fn a_card_makes_way_for_the_one_the_finger_carries(cx: &mut TestAppContext) {
    let mut phone = Phone::open(cx);
    phone
        .cx
        .update(|_, cx| dr_ui::theme::set_reduce_motion(Some(true), cx));
    for filled in [false, true] {
        if filled {
            phone.fill(true);
        }
        let unit = phone.unit();
        let along = |b: Bounds<Pixels>| f32::from(if filled { b.top() } else { b.left() });
        let (first, second) = (phone.card(0, 0).unwrap(), phone.card(1, 0).unwrap());
        let (from, was) = (phone.stored(0).0.unwrap(), phone.stored(1).0.unwrap());
        // To a little before the second card's start.
        let by = (was - from - 1.0) as f32 * unit;
        let by = if filled { (0.0, by) } else { (by, 0.0) };
        phone.hold(first.center());
        let to = first.center() + point(px(by.0), px(by.1));
        phone.touch(TouchPhase::Moved, to);
        let (held, pushed) = (phone.card(0, 0).unwrap(), phone.card(1, 0).unwrap());
        assert!((along(held) - along(second) + unit).abs() < 1.0, "{filled}");
        assert!(
            (along(pushed) - along(second) - 3.0 * unit).abs() < 1.0,
            "{filled}: {pushed:?} {second:?}"
        );
        assert_eq!(phone.stored(1).0, Some(was), "nothing is written yet");
        phone.touch(TouchPhase::Ended, to);
        assert_eq!(
            phone.card(1, 0).unwrap(),
            pushed,
            "{filled}: it stays there"
        );
        phone.wait("the cards to be put", |phone| {
            phone.stored(1).0 != Some(was)
        });
        let (at, next) = (phone.stored(0).0.unwrap(), phone.stored(1).0.unwrap());
        assert!((at - was + 1.0).abs() < 0.05, "{at}");
        assert_eq!(next, at + 4.0);
        phone.reload();
        assert_eq!(phone.card(1, 0).unwrap(), pushed);
    }
}

/// The system takes the finger away (a call, a gesture of its own): what it
/// held goes back, and nothing is written.
#[gpui::test]
fn a_finger_taken_away_puts_the_card_back(cx: &mut TestAppContext) {
    let mut phone = Phone::open(cx);
    let from = phone.at_card(0, 0);
    phone.hold(from);
    let to = from + point(px(90.0), px(60.0));
    phone.touch(TouchPhase::Moved, to);
    assert!(phone.seen("v3-drag-slab".into()).is_some());
    phone.touch(TouchPhase::Cancelled, to);
    assert!(phone.seen("v3-drag-slab".into()).is_none());
    phone.frame();
    assert_eq!(phone.stored(0), (Some(1.0), vec![0]));
    // It glides back.
    phone.wait("the card to be back", |phone| {
        phone.card(0, 0).map(|card| card.center()) == Some(from)
    });
}

/// A pin held and carried goes along the scale; tapped it opens what can be
/// done to it.
#[gpui::test]
fn a_held_pin_goes_along_the_scale_both_ways(cx: &mut TestAppContext) {
    let mut phone = Phone::open(cx);
    let (book, view) = (phone.book.clone(), phone.view.clone());
    call(
        &phone.lib,
        "timeline_view.put_pin",
        json!({"book": book, "view": view, "pin": {"id": "pin-a", "at": 3.0, "label": "卷一"}}),
    );
    phone.reload();
    let stored = |phone: &Phone| {
        let book = Book::load(&phone.lib, &phone.book).unwrap();
        let v3 = book.v3().unwrap();
        let view = v3.timeline_views.iter().find(|v| v.id == phone.view);
        view.unwrap()
            .pins
            .iter()
            .find(|p| p.id == "pin-a")
            .unwrap()
            .at
    };
    let unit = phone.unit();
    let pin = phone.bounds("v3-pin-pin-a".into());
    let line = phone.bounds("v3-pin-guide-pin-a".into());
    assert_eq!(pin.left(), line.left(), "its name begins at its line");
    phone.carry(pin.center(), (4.0 * unit, 0.0));
    // It is there at once and stays, whatever the book still says.
    let along = pin.left() + px(4.0 * unit);
    phone.frame();
    let there = phone.bounds("v3-pin-pin-a".into());
    let line = phone.bounds("v3-pin-guide-pin-a".into());
    assert!(
        (there.left() - along).abs() < px(1.0),
        "{there:?} {along:?}"
    );
    assert_eq!(there.left(), line.left());
    phone.wait("the pin to be put", |phone| stored(phone) > 6.0);
    let there = phone.bounds("v3-pin-pin-a".into());
    assert!(
        (there.left() - along).abs() < px(1.0),
        "{there:?} {along:?}"
    );
    assert!((stored(&phone) - 7.0).abs() < 0.05);
    phone.reload();

    phone.fill(true);
    let pin = phone.bounds("v3-pin-pin-a".into());
    let line = phone.bounds("v3-pin-guide-pin-a".into());
    assert_eq!(pin.top(), line.top(), "filled its line runs across");
    assert!(line.size.width > px(200.0) && line.size.height < px(3.0));
    assert!(pin.right() <= px(50.0), "and its name stands at the left");
    phone.carry(pin.center(), (0.0, -4.0 * unit));
    phone.wait("the pin to be put back", |phone| stored(phone) < 4.0);
    phone.reload();
    let pin = phone.bounds("v3-pin-pin-a".into());
    phone.tap(pin.center());
    assert!(phone.seen("v3-pin-rename".into()).is_some());
}

/// Two taps on an empty lane make an entry there; two on a card open its
/// card, and the second presses nothing that came up under it.
#[gpui::test]
fn two_taps_make_an_entry_where_the_lane_is_empty(cx: &mut TestAppContext) {
    let mut phone = Phone::open(cx);
    let placed = |phone: &Phone| {
        let views = call(
            &phone.lib,
            "timeline_view.list",
            json!({"book": phone.book}),
        );
        let placements = views[0]["placements"].as_array().unwrap().clone();
        placements
            .iter()
            .map(|p| p["at"].as_f64().unwrap())
            .collect::<Vec<_>>()
    };
    let before = placed(&phone).len();
    let at = phone.at_card(0, 0);
    phone.two_taps(at);
    assert_eq!(placed(&phone).len(), before);
    assert_eq!(phone.stored(0), (Some(1.0), vec![0]));
    assert!(phone.sheet_open(), "its card is still up");
    phone.tap(point(px(10.0), px(5.0)));

    let card = phone.card(0, 0).unwrap();
    let lane = phone.lane_middle(1);
    let at = point(card.left() + px(5.0 * phone.unit()), lane.y);
    phone.two_taps(at);
    phone.wait("the entry", |phone| placed(phone).len() == before + 1);
    let made = placed(&phone).into_iter().any(|at| (at - 6.0).abs() < 0.05);
    assert!(made, "where the taps were: {:?}", placed(&phone));
}

/// The plus: a lane, then what goes on it; and a pin where the timeline
/// shows.
#[gpui::test]
fn the_plus_reaches_every_lane_and_a_new_pin(cx: &mut TestAppContext) {
    let mut phone = Phone::open(cx);
    let plus = phone.bounds("v3-timeline-place".into()).center();
    phone.tap(plus);
    let lane = phone.lanes[1].clone();
    let row = phone.bounds(format!("v3-place-on-{lane}"));
    assert!(row.size.height >= px(44.0), "a finger's row: {row:?}");
    phone.tap(row.center());
    assert!(phone.seen("v3-lane-new-entry".into()).is_some());
    phone.tap(point(px(10.0), px(2.0)));
    assert!(phone.seen("v3-lane-new-entry".into()).is_none());

    phone.tap(plus);
    let pin = phone.bounds("v3-place-new-pin".into()).center();
    let pins = |phone: &Phone| {
        let views = call(
            &phone.lib,
            "timeline_view.list",
            json!({"book": phone.book}),
        );
        views[0]["pins"].as_array().unwrap().len()
    };
    let before = pins(&phone);
    phone.tap(pin);
    phone.wait("the pin", |phone| pins(phone) == before + 1);
    let field = phone.bounds("v3-timeline-editor".into());
    assert!(
        field.bottom() < plus.y + px(24.0),
        "its name is written in the head, over the keyboard"
    );
}

/// An entry already on the timeline, picked for one more lane, keeps its
/// place there; for a lane it is on, nothing moves and nothing is written.
#[gpui::test]
fn an_entry_picked_for_another_lane_keeps_its_place(cx: &mut TestAppContext) {
    let mut phone = Phone::open(cx);
    let pick = |phone: &mut Phone, lane: usize| {
        let plus = phone.bounds("v3-timeline-place".into()).center();
        phone.tap(plus);
        let row = phone.bounds(format!("v3-place-on-{}", phone.lanes[lane]));
        phone.tap(row.center());
        let row = format!("v3-entry-picker-{}", phone.cards[0]);
        for _ in 0..80 {
            let at = phone.bounds(row.clone()).center();
            if at.y < px(H - 40.0) {
                phone.tap(at);
                return;
            }
            phone.swipe(point(px(W / 2.0), px(H - 60.0)), (0.0, -120.0));
        }
        panic!("the entry is not in the list");
    };
    let revision = |phone: &Phone| {
        let book = Book::load(&phone.lib, &phone.book).unwrap();
        book.v3().unwrap().revision.clone()
    };
    assert_eq!(phone.stored(0), (Some(1.0), vec![0]));
    pick(&mut phone, 1);
    phone.wait("the hanging", |phone| phone.stored(0).1 == [0, 1]);
    assert_eq!(phone.stored(0).0, Some(1.0));
    phone.reload();
    let (a, b) = (phone.card(0, 0).unwrap(), phone.card(0, 1).unwrap());
    assert_eq!((a.left(), a.size.width), (b.left(), b.size.width));

    let before = revision(&phone);
    pick(&mut phone, 1);
    assert!(phone.seen("v3-lane-new-entry".into()).is_none());
    std::thread::sleep(Duration::from_millis(200));
    phone.frame();
    assert_eq!(revision(&phone), before);

    phone.lib.undo(&Actor::User).unwrap().expect("one step");
    assert_eq!(phone.stored(0), (Some(1.0), vec![0]));
}

/// A new lane comes after the others, and is scrolled to where they leave
/// it no room.
#[gpui::test]
fn a_new_lane_is_scrolled_to(cx: &mut TestAppContext) {
    let mut phone = Phone::open(cx);
    let lanes = |phone: &mut Phone| {
        phone.reload();
        phone
            .timeline
            .read_with(phone.cx, |t, _| t.lanes())
            .into_iter()
            .map(|lane| lane.id)
            .collect::<Vec<_>>()
    };
    for filled in [false, true] {
        if filled {
            phone.fill(true);
        }
        for _ in 0..4 {
            let had = lanes(&mut phone);
            let plus = phone.bounds("v3-timeline-place".into()).center();
            phone.tap(plus);
            let new = phone.bounds("v3-place-new-lane".into()).center();
            phone.tap(new);
            phone.wait("the lane", |phone| lanes(phone).len() == had.len() + 1);
            let now = lanes(&mut phone);
            let last = now.last().unwrap();
            assert!(!had.contains(last), "it comes last");
            let row = phone.bounds(format!("v3-lane-row-{last}"));
            assert!(
                row.bottom() <= px(H) && row.right() <= px(W),
                "{} lanes, filled {filled}: {row:?}",
                now.len()
            );
        }
        let first = lanes(&mut phone)[0].clone();
        let first = phone.bounds(format!("v3-lane-row-{first}"));
        let head = phone.bounds("v3-timeline-header".into());
        assert!(
            first.top() < head.bottom() || first.left() < px(0.0),
            "by then they do not all fit: {first:?}"
        );
    }
}

/// However hard the sheet is flung, it stops with the last card in sight,
/// both ways; and back at its start with the first.
#[gpui::test]
fn a_hard_fling_ends_with_a_card_in_sight(cx: &mut TestAppContext) {
    let mut phone = Phone::open(cx);
    for filled in [false, true] {
        if filled {
            phone.fill(true);
        }
        // Between the names, the pins and the window's edges.
        let first = format!("v3-lane-row-{}", phone.lanes[0]);
        let (rail, name) = (phone.bounds("v3-lane-rail".into()), phone.bounds(first));
        let top = if filled { name.bottom() } else { name.top() };
        let drawer = Bounds::from_corners(point(rail.right(), top), point(px(W), px(H)));
        let track = format!("v3-track-{}", phone.lanes[0]);
        let far = |phone: &mut Phone, by: f32| {
            // Until it goes no further, and three times more against the end.
            let (mut flung, mut against) = (0, 0);
            while against < 3 {
                flung += 1;
                assert!(flung < 60, "it has an end");
                let stood = phone.bounds(track.clone()).origin;
                let from = drawer.center();
                let by = if filled { (0.0, by) } else { (by, 0.0) };
                phone.flick(from, by);
                for _ in 0..4 {
                    std::thread::sleep(Duration::from_millis(8));
                    phone.cx.update(|window, cx| window.simulate_next_frame(cx));
                    phone.frame();
                }
                if phone.bounds(track.clone()).origin == stood {
                    against += 1;
                }
            }
            phone.cx.update(dr_ui::touch::stop_coasting);
            phone.frame();
        };
        let shows = |phone: &mut Phone, card: usize| {
            let card = phone.card(card, 0).expect("the card is drawn");
            let shown = card.intersect(&drawer);
            shown.size.width > px(20.0) && shown.size.height > px(20.0)
        };
        far(&mut phone, -140.0);
        assert!(shows(&mut phone, 2), "the last, filled {filled}");
        far(&mut phone, 140.0);
        assert!(shows(&mut phone, 0), "the first, filled {filled}");
    }
}

/// Over a column a lane's name stays on one row: the columns are wider for
/// it, and scroll.
#[gpui::test]
fn a_lanes_name_does_not_break_over_its_column(cx: &mut TestAppContext) {
    let mut phone = Phone::open(cx);
    let lane = phone.lanes[0].clone();
    call(
        &phone.lib,
        "entry.update",
        json!({"book": phone.book, "id": lane, "title": "知微与远舟之夜行"}),
    );
    phone.reload();
    phone.fill(true);
    let name = phone.bounds(format!("v3-lane-name-{lane}"));
    let row = phone.bounds(format!("v3-lane-row-{lane}"));
    let line = phone
        .cx
        .update(|window, cx| dr_ui::Theme::of(window, cx).scale.line_caption);
    assert!(name.size.height < px(1.5 * line), "one row: {name:?}");
    assert!(name.left() >= row.left() && name.right() <= row.right());
}

/// The zoom draws the story closer round the middle of what shows, and each
/// button is one a finger hits.
#[gpui::test]
fn the_heads_zoom_keeps_the_middle(cx: &mut TestAppContext) {
    let mut phone = Phone::open(cx);
    let over = phone.lane_middle(1) + point(px(200.0), px(0.0));
    phone.swipe(over, (-60.0, 0.0));
    for selector in [
        "v3-timeline-zoom-in",
        "v3-timeline-zoom-out",
        "v3-timeline-locate",
        "v3-timeline-place",
        "v3-timeline-view-actions",
    ] {
        let button = phone.bounds(selector.into());
        assert!(button.size.width >= px(40.0), "{selector} {button:?}");
        assert!(button.right() <= px(W), "{selector} {button:?}");
    }
    let middle = 96.0 + (W - 96.0) / 2.0;
    let from = |phone: &mut Phone| {
        let left = f32::from(phone.card(1, 0).unwrap().left());
        (left - middle) / phone.unit()
    };
    let before = from(&mut phone);
    let zoom = phone.bounds("v3-timeline-zoom-in".into()).center();
    phone.tap(zoom);
    assert!((phone.unit() - 14.0 * 1.25).abs() < 0.01);
    let after = from(&mut phone);
    assert!((before - after).abs() < 0.1, "{before} {after}");
}

/// How far along the story the first lane's card `card` is from `at`, in
/// units of the scale.
fn units_from(phone: &mut Phone, card: usize, at: Point<Pixels>, filled: bool) -> f32 {
    let card = phone.card(card, 0).expect("in sight");
    let off = if filled {
        card.top() - at.y
    } else {
        card.left() - at.x
    };
    f32::from(off) / phone.unit()
}

/// Two fingers do what － and ＋ do, about the place between them, across
/// the half and down the filled one, and take the story along.
#[gpui::test]
fn two_fingers_bring_the_story_nearer_where_they_are(cx: &mut TestAppContext) {
    let mut phone = Phone::open(cx);
    for filled in [false, true] {
        if filled {
            phone.fill(true);
        }
        let was = phone.unit();
        let card = phone.card(1, 0).expect("the card at 8").center();
        let at = card + point(px(if filled { 60.0 } else { 0.0 }), px(20.0));
        let to = at + point(px(12.0), px(-8.0));
        let before = units_from(&mut phone, 1, at, filled);
        phone.pinch(at, to, 1.4);
        assert!((phone.unit() / was - 1.4).abs() < 0.01, "filled {filled}");
        let after = units_from(&mut phone, 1, to, filled);
        assert!(
            (before - after).abs() < 0.1,
            "filled {filled}: {before} {after}"
        );
        assert!(!phone.sheet_open(), "no card was tapped");
        assert_eq!(phone.stored(1), (Some(8.0), vec![0]), "nor moved");
        phone.pinch(to, to, 1.0 / 1.4);
        assert!((phone.unit() - was).abs() < 0.01, "and back");
    }
}

/// The scale stops where the head's buttons stop, and a card is still in
/// sight there.
#[gpui::test]
fn two_fingers_go_as_near_and_as_far_as_the_buttons(cx: &mut TestAppContext) {
    let mut phone = Phone::open(cx);
    for filled in [false, true] {
        if filled {
            phone.fill(true);
        }
        for (times, button) in [
            (40.0, "v3-timeline-zoom-in"),
            (0.01, "v3-timeline-zoom-out"),
        ] {
            let at = phone.card(0, 0).expect("the first card").center();
            phone.pinch(at, at, times);
            let end = phone.unit();
            let more = phone.bounds(button.into()).center();
            phone.tap(more);
            assert_eq!(phone.unit(), end, "filled {filled}, {button}");
            assert!(phone.card(0, 0).is_some(), "filled {filled}, {button}");
        }
    }
}

/// Two fingers on what stands over the lanes are not theirs, nor are two
/// that slid onto the lanes from the head.
#[gpui::test]
fn two_fingers_on_a_card_or_the_head_leave_the_lanes_alone(cx: &mut TestAppContext) {
    let mut phone = Phone::open(cx);
    let was = phone.unit();
    let lane = phone.lane_middle(1);
    let head = phone.bounds("v3-timeline-zoom-in".into()).center();
    phone.pinch(head, lane, 1.5);
    assert_eq!(phone.unit(), was);
    let card = phone.at_card(0, 0);
    phone.tap(card);
    assert!(phone.sheet_open());
    let over = phone.sheet().expect("its card").center();
    phone.pinch(over, over, 1.5);
    phone.pinch(lane, lane, 1.5);
    assert_eq!(phone.unit(), was);
}

/// The scale two fingers left is kept with the book, once they are off.
#[gpui::test]
fn the_scale_two_fingers_left_is_kept(cx: &mut TestAppContext) {
    let mut phone = Phone::open(cx);
    phone.wait("the book's memory", |phone| {
        phone.ws.read_with(phone.cx, |ws, _| ws.book_memory_ready())
    });
    let at = phone.at_card(1, 0);
    phone.pinch(at, at, 1.5);
    let kept = phone.ws.read_with(phone.cx, |ws, _| {
        ws.book_memory("timeline-v3-phone")
            .map(|v| v["zoom"].clone())
    });
    let kept = kept.and_then(|zoom| zoom.as_f64()).expect("kept");
    assert!((kept - 1.5).abs() < 0.01, "{kept}");
}
