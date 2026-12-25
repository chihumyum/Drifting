//! A picture or a PDF over a phone's whole window
//! (docs/rust-rewrite/phone.md, 「工作区以外」).
//!
//! - It is a [`touch::Page`] lying over the picture's own page: its name and
//!   the way back over the picture at the head, a PDF's pages at the foot.
//!   One tap puts both away and brings them back; the picture does not move.
//! - Fitted, a picture lies between the two. Two quick taps show it with one
//!   of its pixels on one of the screen's (a PDF's page in its own size), at
//!   least twice as large as fitted, about where they fell; two more bring
//!   it back. Larger than fitted it goes with the finger, both ways at once,
//!   and glides on when let go. The picture is the page's, so its pixels are
//!   those of the display copy ([`crate::import::DISPLAY_SIDE`]).
//! - A PDF's pages lie one under another and scroll; only those in sight are
//!   rendered. Going back leaves the page under it at the page last read.
//! - Everywhere on it a finger moves the picture, so only one from the left
//!   edge takes the page away.
//! - Two fingers make it larger or smaller where they are, never smaller than
//!   fitted, and take it along ([`touch::pinches`]).

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dr_i18n::keys;
use dr_shell::t;
use dr_ui::Theme;
use dr_ui::anim::{self, Tween};
use dr_ui::tokens::color::Rgb;
use dr_ui::tokens::{glass as g, motion};
use dr_ui::touch;
use gpui::{
    AnyElement, App, AppContext, BoxShadow, Context, DispatchPhase, FocusHandle, Focusable,
    HitboxBehavior, InteractiveElement, IntoElement, ParentElement, Pixels, Point, Render,
    ScrollEvent, SharedString, StatefulInteractiveElement, Styled, Task, TouchDragEvent,
    TouchPhase, WeakEntity, Window, canvas, div, img, point, prelude::FluentBuilder, px,
};

use crate::media::{PdfDoc, Picture};
use crate::page::{MediaPage, Turn, page_turner};
use crate::viewport::{self, Frame};

/// Within this many px of the left side a finger takes the page away.
const EDGE: f32 = 30.0;
/// The head under the system's bar: the way back and the name.
const HEAD: f32 = 52.0;
/// The foot over the system's: a PDF's pages.
const FOOT: f32 = 8.0 + g::PILL_HEIGHT + 2.0 * g::TRAY_PADDING + 8.0;
/// Desk at a PDF page's sides, and between two pages.
const PAGE_SIDE: f32 = 18.0;
const PAGE_GAP: f32 = 14.0;
/// Two quick taps make a picture at least this many times as large.
const LARGER: f32 = 2.0;
/// The second of two taps comes within this, and this near.
const TWICE: Duration = Duration::from_millis(300);
const NEAR: f32 = 32.0;
/// A finger on an enlarged picture that has gone no further than this has
/// tapped it.
const SLOP: f32 = 8.0;
/// A finger that has not moved for this long is at rest.
const AT_REST: Duration = Duration::from_millis(50);
/// The glide after a finger loses its speed by e in this many seconds, and
/// ends under this many px a second.
const GLIDE: f32 = 0.325;
const STILL: f32 = 12.0;

/// The sheets as they lie at zoom 1, from the top left corner of them all.
#[derive(Clone, Debug, PartialEq)]
struct Sheets {
    at: Vec<Frame>,
    size: (f32, f32),
}

/// How large the sheets are shown, and where their top left corner lies in
/// the window.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    zoom: f32,
    x: f32,
    y: f32,
}

impl Sheets {
    /// One picture as large as `room` allows, never past its own pixels.
    fn picture((w, h): (f32, f32), room: Frame) -> Sheets {
        let fit = if w > 0.0 && h > 0.0 {
            1f32.min(room.w / w).min(room.h / h).max(0.0)
        } else {
            0.0
        };
        let size = ((w * fit).round(), (h * fit).round());
        Sheets {
            at: vec![Frame {
                x: 0.0,
                y: 0.0,
                w: size.0,
                h: size.1,
            }],
            size,
        }
    }

    /// A PDF's pages, each as wide as `room` allows, one under another.
    fn pages(pages: &[(f32, f32)], room: Frame) -> Sheets {
        let w = (room.w - 2.0 * PAGE_SIDE).max(1.0);
        let mut y = 0.0;
        let at = pages
            .iter()
            .map(|(pw, ph)| {
                let h = if *pw > 0.0 {
                    (w * ph / pw).round()
                } else {
                    0.0
                };
                let sheet = Frame {
                    x: PAGE_SIDE,
                    y,
                    w,
                    h,
                };
                y += h + PAGE_GAP;
                sheet
            })
            .collect();
        Sheets {
            at,
            size: (room.w, (y - PAGE_GAP).max(0.0)),
        }
    }

    /// `look` held so the sheets' sides come no further in than `room`'s,
    /// and centred the way they are smaller than it.
    fn held(&self, look: Look, room: Frame) -> Look {
        fn along(at: f32, long: f32, from: f32, room: f32) -> f32 {
            if long <= room {
                from + (room - long) / 2.0
            } else {
                at.clamp(from + room - long, from)
            }
        }
        Look {
            zoom: look.zoom,
            x: along(look.x, self.size.0 * look.zoom, room.x, room.w),
            y: along(look.y, self.size.1 * look.zoom, room.y, room.h),
        }
    }

    /// As large as `room` allows, from sheet `i` down.
    fn fitted(&self, i: usize, room: Frame) -> Look {
        let y = self.at.get(i).map_or(0.0, |s| s.y);
        self.held(
            Look {
                zoom: 1.0,
                x: room.x,
                y: room.y - y,
            },
            room,
        )
    }

    /// Where sheet `i` lies in the window.
    fn frame(&self, i: usize, look: Look) -> Frame {
        let s = self.at[i];
        Frame {
            x: look.x + s.x * look.zoom,
            y: look.y + s.y * look.zoom,
            w: s.w * look.zoom,
            h: s.h * look.zoom,
        }
    }

    /// The sheet across the middle of `room`: the last to begin above it.
    fn read(&self, look: Look, room: Frame) -> usize {
        let middle = room.y + room.h / 2.0;
        (0..self.at.len())
            .rev()
            .find(|i| self.frame(*i, look).y <= middle)
            .unwrap_or(0)
    }
}

impl Look {
    /// At `zoom`, what is under `at` staying under it.
    fn zoomed(self, zoom: f32, at: (f32, f32)) -> Look {
        let k = zoom / self.zoom;
        Look {
            zoom,
            x: at.0 - (at.0 - self.x) * k,
            y: at.1 - (at.1 - self.y) * k,
        }
    }

    fn between(self, to: Look, t: f32) -> Look {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Look {
            zoom: mix(self.zoom, to.zoom),
            x: mix(self.x, to.x),
            y: mix(self.y, to.y),
        }
    }
}

/// What it shows.
pub(crate) enum Shows {
    Picture(Picture),
    Pdf(Arc<PdfDoc>),
}

/// A finger moving an enlarged picture.
struct Finger {
    down: Point<Pixels>,
    from: Look,
    moved: bool,
    /// Where it was the last few times it was heard of.
    trail: Vec<(Instant, Point<Pixels>)>,
}

/// The picture over the window.
pub struct Full {
    name: SharedString,
    label: SharedString,
    page: WeakEntity<MediaPage>,
    focus: FocusHandle,
    shows: Shows,
    /// A PDF's pages as rendered: at what scale, and the bitmap.
    rendered: BTreeMap<usize, (f32, Picture)>,
    rendering: BTreeMap<usize, (f32, Task<()>)>,
    /// The page to begin at, until it has been laid out once.
    first: usize,
    look: Option<Look>,
    /// Where a change of size comes from, and how far it is.
    from: Look,
    grows: Tween,
    finger: Option<Finger>,
    /// px a second, and when it was last moved on.
    glide: Option<((f32, f32), Instant)>,
    /// The head and the foot: 1 shown, 0 put away.
    bars: Tween,
    /// A tap waiting for a second one.
    tapped: Option<(Point<Pixels>, Task<()>)>,
}

impl Focusable for Full {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Lays `shows`, called `name`, over the window of `page`, beginning at
/// sheet `first` (from 0).
pub(crate) fn open(
    page: WeakEntity<MediaPage>,
    name: SharedString,
    shows: Shows,
    first: usize,
    window: &mut Window,
    cx: &mut App,
) {
    let full = cx.new(|cx| Full {
        name,
        label: t(cx, keys::shell_ui::BACK_PLAIN),
        page,
        focus: cx.focus_handle(),
        shows,
        rendered: BTreeMap::new(),
        rendering: BTreeMap::new(),
        first,
        look: None,
        from: Look {
            zoom: 1.0,
            x: 0.0,
            y: 0.0,
        },
        grows: Tween::still(1.0),
        finger: None,
        glide: None,
        bars: Tween::still(1.0),
        tapped: None,
    });
    window.focus(&full.focus_handle(cx), cx);
    dr_shell::dialogs::show_in(window.window_handle(), cx, full.into());
}

/// Between the head and the foot, whether or not they show.
fn room(window: &Window, cx: &App) -> Frame {
    let size = window.viewport_size();
    let (top, foot) = (touch::head(cx) + HEAD, touch::edge(cx) + FOOT);
    Frame {
        x: 0.0,
        y: top,
        w: f32::from(size.width),
        h: (f32::from(size.height) - top - foot).max(1.0),
    }
}

impl Full {
    fn sheets(&self, room: Frame) -> Sheets {
        match &self.shows {
            Shows::Picture(p) => Sheets::picture((p.width as f32, p.height as f32), room),
            Shows::Pdf(doc) => Sheets::pages(&doc.pages, room),
        }
    }

    /// Where the sheets lie now.
    fn look(&self, sheets: &Sheets, room: Frame) -> Look {
        let look = self
            .look
            .map_or_else(|| sheets.fitted(self.first, room), |l| sheets.held(l, room));
        self.from.between(look, self.grows.value(anim::now()))
    }

    fn put(&mut self, look: Look, sheets: &Sheets, room: Frame, cx: &mut Context<Self>) {
        let look = sheets.held(look, room);
        self.grows = Tween::still(1.0);
        if self.look != Some(look) {
            self.look = Some(look);
            cx.notify();
        }
    }

    /// Moves to `look` over a moment.
    fn go(&mut self, look: Look, window: &Window, cx: &mut Context<Self>) {
        let room = room(window, cx);
        let sheets = self.sheets(room);
        self.from = self.look(&sheets, room);
        self.look = Some(sheets.held(look, room));
        self.glide = None;
        self.grows = Tween::still(0.0);
        let reduce = Theme::of(window, cx).reduce_motion;
        self.grows
            .retarget_motion(1.0, anim::now(), motion::PAGE_AWAY, reduce);
        cx.notify();
    }

    /// The zoom at which one of the picture's pixels lies on one of the
    /// screen's (a PDF's point on one of the window's).
    fn own_size(&self, sheets: &Sheets, i: usize, window: &Window) -> f32 {
        let natural = match &self.shows {
            Shows::Picture(p) => p.width as f32 / window.scale_factor().max(1.0),
            Shows::Pdf(doc) => doc.pages.get(i).map_or(0.0, |p| p.0),
        };
        let fitted = sheets.at.get(i).map_or(1.0, |s| s.w).max(1.0);
        (natural / fitted).clamp(LARGER, viewport::MAX_ZOOM)
    }

    /// Two fingers on it: larger or smaller about what is between them, never
    /// smaller than fitted, and along with them.
    fn pinched(&mut self, e: touch::Pinch, window: &Window, cx: &mut Context<Self>) {
        let room = room(window, cx);
        let sheets = self.sheets(room);
        let look = self.look(&sheets, room);
        let zoom = (look.zoom * e.by).clamp(1.0, viewport::MAX_ZOOM);
        self.glide = None;
        self.tapped = None;
        let look = look.zoomed(zoom, xy(e.from));
        let along = e.to - e.from;
        let look = Look {
            x: look.x + f32::from(along.x),
            y: look.y + f32::from(along.y),
            ..look
        };
        self.put(look, &sheets, room, cx);
    }

    /// One tap: the bars go or come, unless a second one follows.
    fn tap(&mut self, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        self.glide = None;
        if let Some((first, _wait)) = self.tapped.take()
            && (at - first).magnitude() <= f64::from(NEAR)
        {
            let room = room(window, cx);
            let sheets = self.sheets(room);
            let look = self.look(&sheets, room);
            let zoom = if look.zoom > 1.0 {
                1.0
            } else {
                self.own_size(&sheets, sheets.read(look, room), window)
            };
            self.go(look.zoomed(zoom, xy(at)), window, cx);
            return;
        }
        let reduce = Theme::of(window, cx).reduce_motion;
        let wait = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TWICE).await;
            this.update(cx, |full, cx| {
                full.tapped = None;
                let to = 1.0 - full.bars.to;
                full.bars
                    .retarget_motion(to, anim::now(), motion::PAGE_BLEND, reduce);
                cx.notify();
            })
            .ok();
        });
        self.tapped = Some((at, wait));
    }

    /// A pan of the picture as large as fitted: a PDF scrolls.
    fn scroll(&mut self, e: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let room = room(window, cx);
        let sheets = self.sheets(room);
        let mut look = self.look(&sheets, room);
        let d = touch::pan_delta(e);
        look.x += f32::from(d.x);
        look.y += f32::from(d.y);
        self.glide = None;
        self.put(look, &sheets, room, cx);
    }

    /// A finger on an enlarged picture takes it along, both ways at once;
    /// one from the page's edge is the page's. Whether it was taken.
    fn finger(&mut self, e: &TouchDragEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let room = room(window, cx);
        let sheets = self.sheets(room);
        let now = Instant::now();
        if e.phase == TouchPhase::Started {
            let look = self.look(&sheets, room);
            if look.zoom <= 1.0 || e.start_position.x <= px(EDGE) {
                return false;
            }
            self.glide = None;
            self.finger = Some(Finger {
                down: e.start_position,
                from: look,
                moved: false,
                trail: vec![(now, e.start_position)],
            });
            return true;
        }
        let Some(finger) = &mut self.finger else {
            return false;
        };
        let by = e.position - finger.down;
        match e.phase {
            TouchPhase::Ended => {
                let (moved, speed) = (finger.moved, finger.speed(now));
                self.finger = None;
                if !moved {
                    self.tap(e.position, window, cx);
                } else if speed.0.hypot(speed.1) > STILL {
                    self.glide = Some((speed, now));
                    cx.notify();
                }
            }
            TouchPhase::Cancelled => self.finger = None,
            _ => {
                finger.moved |= by.magnitude() > f64::from(SLOP);
                finger.trail.push((now, e.position));
                if finger.trail.len() > 5 {
                    finger.trail.remove(0);
                }
                if finger.moved {
                    let from = finger.from;
                    let look = Look {
                        x: from.x + f32::from(by.x),
                        y: from.y + f32::from(by.y),
                        ..from
                    };
                    self.put(look, &sheets, room, cx);
                }
            }
        }
        true
    }

    /// Moves the picture on after a finger let it go.
    fn glides(&mut self, sheets: &Sheets, room: Frame, window: &mut Window) {
        let Some(((vx, vy), last)) = self.glide else {
            return;
        };
        let now = Instant::now();
        let dt = now.duration_since(last).as_secs_f32().min(0.05);
        let look = self.look(sheets, room);
        let to = sheets.held(
            Look {
                x: look.x + vx * dt,
                y: look.y + vy * dt,
                ..look
            },
            room,
        );
        let kept = (-dt / GLIDE).exp();
        // Against a side it goes no further that way.
        let on = |v: f32, went: bool| if went || dt == 0.0 { v * kept } else { 0.0 };
        let v = (on(vx, to.x != look.x), on(vy, to.y != look.y));
        self.look = Some(to);
        self.glide = (v.0.hypot(v.1) > STILL).then_some((v, now));
        anim::keep_going(self.glide.is_some(), window);
    }

    /// Renders the PDF's pages in sight and the ones beside them, and lets go
    /// of the others.
    fn keep_rendered(
        &mut self,
        sheets: &Sheets,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Shows::Pdf(doc) = &self.shows else {
            return;
        };
        let doc = doc.clone();
        let high = f32::from(window.viewport_size().height);
        let near = |i: usize| {
            let f = sheets.frame(i, look);
            f.y < high * 1.5 && f.y + f.h > -high * 0.5
        };
        let (kept, gone): (BTreeMap<_, _>, BTreeMap<_, _>) = std::mem::take(&mut self.rendered)
            .into_iter()
            .partition(|(i, _)| near(*i));
        self.rendered = kept;
        for (_, (_, picture)) in gone {
            let _ = window.drop_image(picture.image);
        }
        self.rendering.retain(|i, _| near(*i));
        for i in (0..sheets.at.len()).filter(|i| near(*i)) {
            let f = sheets.frame(i, look);
            let want = viewport::render_scale(doc.pages[i], (f.w, f.h), window.scale_factor());
            let had = self.rendered.get(&i).map(|(s, _)| *s);
            let made = |s: f32| !viewport::needs_rerender(s, want);
            if had.is_some_and(made) || self.rendering.get(&i).is_some_and(|(s, _)| made(*s)) {
                continue;
            }
            // One that only changes its size waits until that has settled.
            let wait = had.is_some().then(|| Duration::from_millis(120));
            let doc = doc.clone();
            let task = cx.spawn_in(window, async move |this, cx| {
                if let Some(wait) = wait {
                    cx.background_executor().timer(wait).await;
                }
                let made = cx
                    .background_executor()
                    .spawn(async move { doc.render(i, want) })
                    .await;
                this.update_in(cx, |full, window, cx| {
                    full.rendering.remove(&i);
                    match made {
                        Ok(picture) => {
                            if let Some((_, old)) = full.rendered.insert(i, (want, picture)) {
                                let _ = window.drop_image(old.image);
                            }
                        }
                        Err(trouble) => {
                            log::warn!("material: page {}: {trouble:?}", i + 1);
                        }
                    }
                    cx.notify();
                })
                .ok();
            });
            self.rendering.insert(i, (want, task));
        }
    }

    /// Shows page `to` (from 0) of a PDF.
    fn turn_to(&mut self, to: usize, window: &Window, cx: &mut Context<Self>) {
        let room = room(window, cx);
        let sheets = self.sheets(room);
        let look = self.look(&sheets, room);
        let top = sheets.at.get(to).map_or(0.0, |s| s.y);
        self.go(
            Look {
                y: room.y - top * look.zoom,
                ..look
            },
            window,
            cx,
        );
    }

    /// Which sheet is read, from 0.
    pub fn read(&self, window: &Window, cx: &App) -> usize {
        let room = room(window, cx);
        let sheets = self.sheets(room);
        let look = self
            .look
            .map_or_else(|| sheets.fitted(self.first, room), |l| sheets.held(l, room));
        sheets.read(look, room)
    }

    /// How much larger than fitted it is shown.
    pub fn zoom(&self) -> f32 {
        self.look.map_or(1.0, |l| l.zoom)
    }

    /// Whether the head and the foot show (or are coming).
    pub fn has_bars(&self) -> bool {
        self.bars.to > 0.0
    }

    /// Goes, the page under it at the page last read.
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.shows, Shows::Pdf(_)) {
            let read = self.read(window, cx) as u32 + 1;
            self.page.update(cx, |page, cx| page.turn_to(read, cx)).ok();
        }
        for (_, (_, picture)) in std::mem::take(&mut self.rendered) {
            let _ = window.drop_image(picture.image);
        }
        let id = cx.entity_id();
        dr_shell::dialogs::hide(cx, id);
    }
}

impl Finger {
    /// How fast it was going when it lifted at `now`, px a second.
    fn speed(&self, now: Instant) -> (f32, f32) {
        let (Some((t0, a)), Some((t1, b))) = (self.trail.first(), self.trail.last()) else {
            return (0.0, 0.0);
        };
        let dt = t1.duration_since(*t0).as_secs_f32();
        if dt <= 0.0 || now.duration_since(*t1) > AT_REST {
            return (0.0, 0.0);
        }
        (f32::from(b.x - a.x) / dt, f32::from(b.y - a.y) / dt)
    }
}

fn xy(at: Point<Pixels>) -> (f32, f32) {
    (f32::from(at.x), f32::from(at.y))
}

/// The edge and fall a PDF's page has on the desk.
fn page_shadow(ink: Rgb, (edge, fall): (f32, f32)) -> Vec<BoxShadow> {
    vec![
        BoxShadow {
            color: ink.alpha(edge),
            offset: point(px(0.0), px(0.0)),
            blur_radius: px(0.0),
            spread_radius: px(1.0),
            inset: false,
        },
        BoxShadow {
            color: ink.alpha(fall),
            offset: point(px(0.0), px(2.0)),
            blur_radius: px(14.0),
            spread_radius: px(0.0),
            inset: false,
        },
    ]
}

impl Render for Full {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let room = room(window, cx);
        let sheets = self.sheets(room);
        self.glides(&sheets, room, window);
        let look = self.look(&sheets, room);
        self.keep_rendered(&sheets, look, window, cx);
        let now = anim::now();
        anim::keep_going(!self.grows.settled(now) || !self.bars.settled(now), window);
        let bars = self.bars.value(now);
        let high = f32::from(window.viewport_size().height);
        let pdf = matches!(self.shows, Shows::Pdf(_));

        let drawn: Vec<AnyElement> = (0..sheets.at.len())
            .map(|i| (i, sheets.frame(i, look)))
            .filter(|(_, f)| f.y < high && f.y + f.h > 0.0)
            .map(|(i, f)| {
                let picture = match &self.shows {
                    Shows::Picture(p) => Some(p.image.clone()),
                    Shows::Pdf(_) => self.rendered.get(&i).map(|(_, p)| p.image.clone()),
                };
                div()
                    .debug_selector(move || format!("full-sheet-{i}"))
                    .absolute()
                    .left(px(f.x))
                    .top(px(f.y))
                    .w(px(f.w))
                    .h(px(f.h))
                    .when(pdf, |el| {
                        el.bg(gpui::white())
                            .shadow(page_shadow(p.shadow_ink, p.page_shadow))
                    })
                    .children(picture.map(|image| img(image).size_full()))
                    .into_any_element()
            })
            .collect();

        let this = cx.entity();
        let (drags, two) = (this.clone(), cx.weak_entity());
        let stage = div()
            .id("full-stage")
            .absolute()
            .inset_0()
            .overflow_hidden()
            .on_click(cx.listener(|full, e: &gpui::ClickEvent, window, cx| {
                // The second of two taps whose first opened this one.
                if e.click_count() > 1 && full.tapped.is_none() {
                    return;
                }
                full.tap(e.position(), window, cx);
            }))
            .on_scroll(cx.listener(Self::scroll))
            .child(touch::pinches("material-full", move |e, window, cx| {
                two.update(cx, |full, cx| full.pinched(e, window, cx)).ok();
            }))
            .children(drawn)
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |_, hitbox, window, _| {
                        window.on_mouse_event(move |e: &TouchDragEvent, phase, window, cx| {
                            if phase == DispatchPhase::Bubble
                                && (e.phase != TouchPhase::Started || hitbox.is_hovered(window))
                                && drags.update(cx, |full, cx| full.finger(e, window, cx))
                            {
                                window.prevent_default();
                                cx.stop_propagation();
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            );

        let count = sheets.at.len();
        let foot = (count > 1 && bars > 0.0).then(|| {
            let read = sheets.read(look, room);
            let turns = this.clone();
            let turn: Turn = Rc::new(move |step, window, cx| {
                turns.update(cx, |full, cx| {
                    let to = full.read(window, cx).saturating_add_signed(step as isize);
                    full.turn_to(to.min(count - 1), window, cx);
                });
            });
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(touch::edge(cx) + 8.0))
                .flex()
                .justify_center()
                .opacity(bars)
                .child(page_turner("full", read + 1, count, turn, window, cx))
        });
        let body = div().relative().size_full().child(stage).children(foot);
        let page = touch::Page::new(
            "material-full",
            self.name.clone(),
            self.label.clone(),
            move |window, cx| this.update(cx, |full, cx| full.close(window, cx)),
        )
        .from_edge(EDGE)
        .over(bars)
        .render(body, window, cx);
        div()
            .absolute()
            .inset_0()
            .track_focus(&self.focus)
            .key_context("MaterialLightbox")
            .on_action(
                cx.listener(|full, _: &dr_shell::actions::Dismiss, window, cx| {
                    full.close(window, cx);
                }),
            )
            .child(page)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Frame = Frame {
        x: 0.0,
        y: 100.0,
        w: 400.0,
        h: 600.0,
    };

    #[test]
    fn a_picture_lies_between_the_bars_and_grows_about_the_tap() {
        let sheets = Sheets::picture((1600.0, 800.0), ROOM);
        let fit = sheets.fitted(0, ROOM);
        assert_eq!(
            sheets.frame(0, fit),
            Frame {
                x: 0.0,
                y: 300.0,
                w: 400.0,
                h: 200.0
            }
        );
        // 4×: 1600 × 800. What was at (100, 400) is still there.
        let at = (100.0, 400.0);
        let look = sheets.held(fit.zoomed(4.0, at), ROOM);
        assert_eq!(
            ((at.0 - look.x) / 4.0, (at.1 - look.y) / 4.0),
            (100.0, 100.0)
        );
        // Its sides come no further in than the room's.
        let far = Look {
            x: 900.0,
            y: -9000.0,
            ..look
        };
        let held = sheets.held(far, ROOM);
        assert_eq!((held.x, held.y), (0.0, 700.0 - 800.0));
        // Fitted again, it lies where it did.
        assert_eq!(sheets.held(look.zoomed(1.0, at), ROOM), fit);
    }

    #[test]
    fn a_small_picture_is_not_blown_up() {
        let sheets = Sheets::picture((120.0, 90.0), ROOM);
        assert_eq!(sheets.size, (120.0, 90.0));
    }

    #[test]
    fn pages_lie_one_under_another() {
        let pages = [(200.0, 400.0); 3];
        let sheets = Sheets::pages(&pages, ROOM);
        assert_eq!(sheets.at[1].y, 728.0 + PAGE_GAP);
        assert_eq!(sheets.size, (400.0, 3.0 * 728.0 + 2.0 * PAGE_GAP));
        let first = sheets.fitted(0, ROOM);
        assert_eq!(first.y, 100.0, "the first page begins under the head");
        assert_eq!(sheets.read(first, ROOM), 0);
        let second = sheets.fitted(1, ROOM);
        assert_eq!(sheets.frame(1, second).y, 100.0);
        assert_eq!(sheets.read(second, ROOM), 1);
        let end = sheets.held(Look { y: -9e9, ..first }, ROOM);
        let last = sheets.frame(2, end);
        assert_eq!(last.y + last.h, 700.0, "the last ends over the foot");
    }
}
