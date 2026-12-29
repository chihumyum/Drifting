//! The tour on screen (the 0.1 client's `CoachTour.tsx`): a ring of
//! waiting glass round the control a step is about and a card beside it, in
//! the hover card's shell, with Skip, Back and Next. Nothing else is covered
//! or dimmed, so the author can use what the ring points at.
//!
//! The tour draws in the floating layer, after the window's own tree, so it
//! reads the anchors of the very frame it draws in ([`super::anchor`]): the
//! ring and the card follow their control as it moves, and a step whose
//! control was not drawn is passed over in the frame after. A control the
//! shell draws only for the step pointing at it (the dock's 「＋」, asked
//! for through [`TourView::points_at`]) counts as missing only in a frame
//! drawn for that step.

use std::{
    cell::RefCell,
    time::{Duration, Instant},
};

use dr_i18n::keys;
use dr_shell::t;
use dr_ui::{
    anim::{self, Tween},
    components::{
        Button,
        menu::{float_shadow, slab_edge},
        overlay::{self, Layer, Place},
    },
    fonts::{Role, weight},
    glass::{self, GlassState, Ground, Kind, Mode, Spec, Tone},
    style::DrStyled as _,
    text::wrapped,
    theme::Theme,
    tokens::{Easing, Motion, menu as m, motion, radius, space},
};
use gpui::{
    AnyElement, App, Bounds, Context, Element, ElementId, Empty, FocusHandle, GlobalElementId,
    InspectorElementId, InteractiveElement as _, IntoElement, LayoutId, ParentElement as _, Pixels,
    Point, Render, SharedString, Size, StatefulInteractiveElement as _, Style, Styled as _, Task,
    Window, WindowId, div, point, prelude::FluentBuilder as _, px, size,
};

use super::{
    Back, KEY_CONTEXT, Next, Skip,
    anchor::{self, Shown},
    geometry,
    steps::{Step, Target, shortcut_text},
};

/// The tour comes up this long after the workspace shows uncovered
/// (`WORKSPACE_TOUR_DELAY_MS`).
pub const START_DELAY: Duration = Duration::from_millis(700);
/// The card's width (guide.css `.guide-card`, 20px wider than a hover card
/// for the step count beside the title).
pub const CARD_WIDTH: f32 = 268.0;
/// A step's words fade in as a block (guide.css `guide-card-text-in`).
const TEXT_IN: Motion = Motion::new(Duration::from_millis(180), Easing::EASE_OUT);

/// Where the tour stands, for tests and the debug bridge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TourState {
    /// The step shown, by its place in the tour.
    pub step: usize,
    pub id: &'static str,
    /// What it points at.
    pub target: Bounds<Pixels>,
    /// Where the ring is heading (it glides there).
    pub ring: Bounds<Pixels>,
    /// Pointing at the fallback (a closed sidebar's toggle).
    pub fallback: bool,
    /// Where the card is heading.
    pub card: Bounds<Pixels>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Started; comes up [`START_DELAY`] after the workspace shows.
    Waiting,
    Showing,
    Done,
}

/// Which step's card a frame was built with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Built {
    step: usize,
    fallback: bool,
}

/// Values gliding together along the Dock pill's motion (the ring and the
/// card slide to the next control together).
#[derive(Clone, Copy, Debug)]
struct Glide<const N: usize>([Tween; N]);

impl<const N: usize> Glide<N> {
    fn still(to: [f32; N]) -> Self {
        Glide(to.map(Tween::still))
    }

    fn aim(&mut self, to: [f32; N], now: Instant, reduce: bool) {
        for (tween, v) in self.0.iter_mut().zip(to) {
            tween.retarget_motion(v, now, motion::DOCK_PILL, reduce);
        }
    }

    fn at(&self, now: Instant) -> [f32; N] {
        self.0.map(|t| t.value(now))
    }

    fn moving(&self, now: Instant) -> bool {
        self.0.iter().any(|t| !t.settled(now))
    }

    /// Glides to `to`, or starts there.
    fn toward(slot: &mut Option<Self>, to: [f32; N], now: Instant, reduce: bool) {
        match slot {
            Some(glide) => glide.aim(to, now, reduce),
            None => *slot = Some(Glide::still(to)),
        }
    }
}

fn rect(v: [f32; 4]) -> Bounds<Pixels> {
    Bounds::new(point(px(v[0]), px(v[1])), size(px(v[2]), px(v[3])))
}

/// One window's tour.
pub(crate) struct TourView {
    window: WindowId,
    guide: &'static str,
    steps: &'static [Step],
    phase: Phase,
    timer: Option<Task<()>>,
    covered: bool,
    index: usize,
    forward: bool,
    /// The anchors of the last frame drawn.
    shown: Option<Shown>,
    /// The step the frame whose anchors are in `shown` was drawn for.
    shown_for: Option<usize>,
    /// The controls the shell draws only for a step pointing at them: it
    /// asks [`Self::points_at`] about them.
    on_demand: RefCell<Vec<&'static str>>,
    /// The step the frame being drawn is for (the step when it began).
    drawing_for: usize,
    /// The viewport those anchors were drawn in.
    viewport: Option<Size<Pixels>>,
    placed: Option<TourState>,
    /// x, y, width, height, corner.
    ring: Option<Glide<5>>,
    card_at: Option<Glide<2>>,
    text_in: Tween,
    text_step: Option<usize>,
    glass: GlassState,
    reduce: bool,
    /// A step has been on screen: only then does ending count as seen.
    shown_any: bool,
    focus: FocusHandle,
    focused_step: Option<usize>,
    /// The author asked for the step that comes up next.
    walked: bool,
    /// What had the keyboard before the card took it.
    before: Option<FocusHandle>,
}

impl TourView {
    pub(crate) fn new(
        window: WindowId,
        guide: &'static str,
        steps: &'static [Step],
        cx: &mut Context<Self>,
    ) -> TourView {
        TourView {
            window,
            guide,
            steps,
            phase: Phase::Waiting,
            timer: None,
            covered: false,
            index: 0,
            forward: true,
            shown: None,
            shown_for: None,
            on_demand: RefCell::default(),
            drawing_for: 0,
            viewport: None,
            placed: None,
            ring: None,
            card_at: None,
            text_in: Tween::still(1.0),
            text_step: None,
            // `.glass--waiting` in the accent: drifting on its own.
            glass: GlassState::new(
                Kind::Hidden,
                Mode {
                    waiting: true,
                    ..Mode::default()
                },
                false,
            ),
            reduce: false,
            shown_any: false,
            focus: cx.focus_handle(),
            focused_step: None,
            walked: false,
            before: None,
        }
    }

    pub(crate) fn running(&self) -> bool {
        self.phase != Phase::Done
    }

    pub(crate) fn state(&self) -> Option<TourState> {
        (self.phase == Phase::Showing && !self.covered)
            .then_some(self.placed)
            .flatten()
    }

    /// Whether the step it shows, or is making for, points at `id`: the
    /// shell draws a control only on demand (the dock's 「＋」) when this
    /// says so. Asking marks `id` as such a control, so a step pointing at
    /// it waits for a frame drawn for it before it is passed over.
    pub(crate) fn points_at(&self, id: &'static str) -> bool {
        {
            let mut asked = self.on_demand.borrow_mut();
            if !asked.contains(&id) {
                asked.push(id);
            }
        }
        self.phase == Phase::Showing
            && !self.covered
            && self
                .steps
                .get(self.index)
                .is_some_and(|step| step.targets.contains(&id))
    }

    /// Covered by a filled panel or the opening wait: put away, and back at
    /// the first step when it shows again. The delay before it first comes
    /// up counts only while it is uncovered.
    pub(crate) fn set_covered(&mut self, covered: bool, window: &Window, cx: &mut Context<Self>) {
        if covered && !self.covered && self.phase == Phase::Showing {
            self.rewind();
        }
        self.covered = covered;
        match self.phase {
            Phase::Waiting if covered => self.timer = None,
            Phase::Waiting if self.timer.is_none() => {
                self.timer = Some(cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(START_DELAY).await;
                    this.update(cx, |tour, cx| {
                        if tour.phase == Phase::Waiting {
                            tour.phase = Phase::Showing;
                            cx.notify();
                        }
                    })
                    .ok();
                }));
            }
            _ => {}
        }
        anchor::listen(self.window, self.phase == Phase::Showing && !covered);
    }

    fn rewind(&mut self) {
        self.index = 0;
        self.forward = true;
        self.shown = None;
        self.shown_for = None;
        self.placed = None;
        self.ring = None;
        self.card_at = None;
        self.text_step = None;
        self.focused_step = None;
        // A different book or a modal can own the keyboard while covered.
        // Capture that current destination when the next step comes up.
        self.before = None;
    }

    /// Next (or Done on the last step) and Back.
    fn go(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.phase != Phase::Showing {
            return;
        }
        if forward && self.index + 1 >= self.steps.len() {
            self.finish(window, cx);
        } else {
            self.forward = forward;
            self.walked = true;
            self.index = if forward {
                self.index + 1
            } else {
                self.index.saturating_sub(1)
            };
        }
        cx.notify();
    }

    /// Finished or skipped: remembered as seen on this device, and the
    /// keyboard goes back where it was. A tour that found nothing to point
    /// at ends without counting as seen (it comes again with the next book).
    pub(crate) fn finish(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.phase == Phase::Done {
            return;
        }
        self.phase = Phase::Done;
        self.timer = None;
        self.placed = None;
        anchor::listen(self.window, false);
        // After this update (the store may write the settings, which
        // repaints every window): not tied to the tour, which may be gone.
        let guide = self.guide;
        if self.shown_any {
            App::defer(cx, move |cx| super::mark_seen(guide, cx));
        }
        let before = self.before.take();
        if self.focus.contains_focused(window, cx)
            && let Some(before) = before
        {
            cx.defer_in(window, move |_, window, cx| window.focus(&before, cx));
        }
    }

    /// A frame that only looks for the step it is making for: the card it
    /// shows stays as it is meanwhile (no blink), and the frame after reads
    /// this one's anchors.
    fn look(&mut self, now: Instant, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let entity = cx.entity();
        let card = self.placed.map(|placed| {
            let target = Target {
                rect: placed.target,
                fallback: placed.fallback,
            };
            let built = Built {
                step: placed.step,
                fallback: placed.fallback,
            };
            let fade = self.text_in.value(now);
            (built, self.card(placed.step, target, fade, window, cx))
        });
        anim::keep_going(true, window);
        overlay::float(Place::Center, Layer::Popover, TourLayer::new(entity, card))
            .into_any_element()
    }

    /// The step to show from `index` on in the tour's direction: the first
    /// whose control (or fallback) is on screen. A step pointing at a
    /// control drawn on demand is passed over only when a frame drawn for
    /// it did not draw that control; until then it asks for one
    /// ([`Settle::Look`]). Back past the first step turns forward; forward
    /// past the last ends the tour ([`Settle::End`]).
    fn settle(&mut self, shown: &Shown, viewport: Size<Pixels>) -> Settle {
        let n = self.steps.len();
        let mut i = self.index.min(n.saturating_sub(1));
        for _ in 0..=2 * n {
            let Some(step) = self.steps.get(i) else {
                return Settle::End;
            };
            if let Some(target) = step.resolve(shown, viewport) {
                self.index = i;
                return Settle::At(i, target);
            }
            let on_demand = {
                let asked = self.on_demand.borrow();
                step.targets.iter().any(|id| asked.contains(id))
            };
            if on_demand && self.shown_for != Some(i) {
                self.index = i;
                return Settle::Look;
            }
            if self.forward {
                i += 1;
                if i >= n {
                    return Settle::End;
                }
            } else if i == 0 {
                self.forward = true;
            } else {
                i -= 1;
            }
        }
        Settle::End
    }

    /// What the frame being drawn shows: called from the floating layer
    /// with its anchors. `None` for `built` asks only to look.
    fn follow(
        &mut self,
        shown: Shown,
        built: Option<Built>,
        card: Option<Size<Pixels>>,
        viewport: Size<Pixels>,
        now: Instant,
    ) -> Followed {
        let found = built.and_then(|b| {
            self.steps[b.step]
                .resolve(&shown, viewport)
                .filter(|t| t.fallback == b.fallback)
                .map(|t| (b, t))
        });
        self.shown = Some(shown);
        self.shown_for = Some(self.drawing_for);
        let reduce = self.reduce;
        if let Some((built, target)) = found {
            let ring = geometry::ring(target.rect, viewport);
            let b = ring.bounds;
            let to = [
                f32::from(b.origin.x),
                f32::from(b.origin.y),
                f32::from(b.size.width),
                f32::from(b.size.height),
                ring.radius,
            ];
            Glide::toward(&mut self.ring, to, now, reduce);
            if let Some(card) = card {
                let at = geometry::card_origin(b, card, viewport);
                Glide::toward(
                    &mut self.card_at,
                    [f32::from(at.x), f32::from(at.y)],
                    now,
                    reduce,
                );
                self.shown_any = true;
                self.placed = Some(TourState {
                    step: built.step,
                    id: self.steps[built.step].id,
                    target: target.rect,
                    ring: b,
                    fallback: target.fallback,
                    card: Bounds::new(at, card),
                });
            }
        }
        let ring = self.ring.map(|g| {
            let v = g.at(now);
            (rect([v[0], v[1], v[2], v[3]]), v[4])
        });
        let card_at = self.card_at.map(|g| {
            let v = g.at(now);
            point(px(v[0]), px(v[1]))
        });
        Followed {
            ring,
            card_at,
            // Another step, or the other sentence: build the card again.
            again: found.is_none(),
            moving: self.ring.is_some_and(|g| g.moving(now))
                || self.card_at.is_some_and(|g| g.moving(now)),
        }
    }

    fn card(
        &self,
        index: usize,
        target: Target,
        fade: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let s = theme.scale;
        let step = &self.steps[index];
        let title = t(cx, step.title);
        let body = t(cx, step.body(target.fallback));
        let shortcuts: Vec<SharedString> = step
            .shortcuts
            .iter()
            .filter_map(|k| shortcut_text(*k, cx))
            .collect();
        let last = index + 1 == self.steps.len();
        // The step count and the shortcuts are index type: numbers and keys
        // written plainly, no keycaps or capsules.
        let index_type = |el: gpui::Div| el.font_role(Role::Index).text_color(p.muted().solid());
        let head = div()
            .flex()
            .flex_row()
            .items_baseline()
            .justify_between()
            .gap(px(space::S5))
            .child(
                div()
                    .min_w_0()
                    .weight(weight::SEMIBOLD)
                    .text_color(p.ink(1).solid())
                    .child(title.clone()),
            )
            .child(index_type(div().flex_none()).child(format!(
                "{} / {}",
                index + 1,
                self.steps.len()
            )));
        let words = div()
            .relative()
            .opacity(fade)
            .flex()
            .flex_col()
            .gap(px(space::S2))
            .pt(px(space::S5))
            .px(px(m::HOVER_CARD_PAD))
            .pb(px(space::S4))
            .child(head)
            .child(wrapped(body))
            .when(!shortcuts.is_empty(), |el| {
                el.child(
                    index_type(div())
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap_x(px(space::S6))
                        .gap_y(px(space::S1))
                        .children(shortcuts),
                )
            });
        let view = cx.entity();
        let (skip, back, next) = (view.clone(), view.clone(), view);
        let turns = div()
            .ml_auto()
            .flex_none()
            .flex()
            .flex_row()
            .gap(px(space::S2))
            .when(index > 0, |el| {
                el.child(
                    Button::new("tour-back", t(cx, keys::guide::BACK))
                        .small()
                        .on_click(move |_, window, cx| {
                            back.update(cx, |tour, cx| tour.go(false, window, cx))
                        }),
                )
            })
            .child(
                Button::new(
                    "tour-next",
                    t(
                        cx,
                        if last {
                            keys::guide::DONE
                        } else {
                            keys::guide::NEXT
                        },
                    ),
                )
                .primary()
                .small()
                .on_click(move |_, window, cx| {
                    next.update(cx, |tour, cx| tour.go(true, window, cx))
                }),
            );
        // In the longer languages the two that turn the steps go under the
        // one that ends them, together.
        let actions = div()
            .relative()
            .mx(px(m::HOVER_CARD_PAD))
            .pt(px(space::S3))
            .pb(px(space::S4))
            .border_t(px(m::SEPARATOR))
            .border_color(p.hairline())
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(space::S2))
            .child(
                Button::new("tour-skip", t(cx, keys::guide::SKIP))
                    .text()
                    .small()
                    .on_click(move |_, window, cx| {
                        skip.update(cx, |tour, cx| {
                            tour.finish(window, cx);
                            cx.notify();
                        })
                    }),
            )
            .child(turns);
        glass::surface(
            Ground::flat(p.desk),
            div()
                .id("tour-card")
                .absolute()
                .top_0()
                .left_0()
                .w(px(CARD_WIDTH))
                .rounded(px(radius::SHEET))
                .shadow(float_shadow(p))
                .occlude()
                .key_context(KEY_CONTEXT)
                .track_focus(&self.focus)
                // A press on the card moves the keyboard here: where it is
                // now has it back, not where it was when the step came up.
                .capture_any_mouse_down(cx.listener(|tour, _, window, cx| {
                    if !tour.focus.contains_focused(window, cx) {
                        tour.before = window.focused(cx);
                    }
                }))
                .on_action(cx.listener(|tour, _: &Next, window, cx| tour.go(true, window, cx)))
                .on_action(cx.listener(|tour, _: &Back, window, cx| tour.go(false, window, cx)))
                .on_action(cx.listener(|tour, _: &Skip, window, cx| {
                    tour.finish(window, cx);
                    cx.notify();
                }))
                .font_role(Role::Ui)
                .type_px(s.secondary, s.line_body)
                .text_color(p.ink(2).solid())
                .role(gpui::Role::Dialog)
                .aria_label(title)
                .child(slab_edge(p, radius::SHEET))
                .child(words)
                .child(actions),
        )
        .into_any_element()
    }
}

impl Render for TourView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.covered || self.phase != Phase::Showing {
            return Empty.into_any_element();
        }
        anchor::listen(self.window, true);
        let theme = Theme::of(window, cx);
        let now = anim::now();
        if theme.reduce_motion != self.reduce {
            self.reduce = theme.reduce_motion;
            self.glass.set_reduce_motion(self.reduce);
            self.glass.retarget(now);
        }
        let entity = cx.entity();
        self.drawing_for = self.index;
        // A resize moves the real controls. Do not interpret coordinates from
        // the old viewport as a missing control and skip this step; first
        // collect the anchors laid out in this viewport.
        let viewport = window.viewport_size();
        if self.viewport != Some(viewport) {
            self.viewport = Some(viewport);
            self.shown = None;
        }
        // Nothing seen yet: one frame to look round.
        let Some(shown) = self.shown.take() else {
            return overlay::float(Place::Center, Layer::Popover, TourLayer::new(entity, None))
                .into_any_element();
        };
        let found = self.settle(&shown, window.viewport_size());
        self.shown = Some(shown);
        let (index, target) = match found {
            Settle::At(index, target) => (index, target),
            Settle::Look => return self.look(now, window, cx),
            Settle::End => {
                self.finish(window, cx);
                return Empty.into_any_element();
            }
        };
        if self.text_step != Some(index) {
            self.text_step = Some(index);
            self.text_in = Tween::still(0.0);
            self.text_in.retarget_motion(1.0, now, TEXT_IN, self.reduce);
        }
        anim::keep_going(!self.text_in.settled(now), window);
        // Next takes the keyboard when a step comes up, so Return walks the
        // tour and Esc skips it. Not from a text, until the author has
        // pressed on the card: they may be writing in it, and what they type
        // goes on into it.
        if self.focused_step != Some(index) {
            self.focused_step = Some(index);
            if !self.focus.contains_focused(window, cx) {
                self.before = window.focused(cx);
            }
            if std::mem::take(&mut self.walked) || !in_text(window) {
                let focus = self.focus.clone();
                cx.defer_in(window, move |_, window, cx| window.focus(&focus, cx));
            }
        }
        let card = self.card(index, target, self.text_in.value(now), window, cx);
        let built = Built {
            step: index,
            fallback: target.fallback,
        };
        overlay::float(
            Place::Center,
            Layer::Popover,
            TourLayer::new(entity, Some((built, card))),
        )
        .into_any_element()
    }
}

/// Whether the keyboard is in a text: a page's prose, or a field.
fn in_text(window: &Window) -> bool {
    use dr_ui::input::{area, field};
    window.context_stack().iter().any(|context| {
        [
            dr_shell::keymap::EDITOR,
            area::KEY_CONTEXT,
            field::KEY_CONTEXT,
        ]
        .iter()
        .any(|text| context.contains(text))
    })
}

/// What [`TourView::settle`] found.
enum Settle {
    /// This step, pointing there.
    At(usize, Target),
    /// The step it is making for points at a control drawn on demand, and
    /// the frame was not drawn for it: one more frame to look.
    Look,
    /// Nothing left: the tour ends.
    End,
}

/// What a frame of the floating layer shows.
struct Followed {
    ring: Option<(Bounds<Pixels>, f32)>,
    card_at: Option<Point<Pixels>>,
    again: bool,
    moving: bool,
}

/// The window-sized floating layer: it reads the frame's anchors, then
/// places the ring and the card. Only the card takes the pointer.
struct TourLayer {
    view: gpui::Entity<TourView>,
    built: Option<Built>,
    card: Option<AnyElement>,
}

impl TourLayer {
    fn new(view: gpui::Entity<TourView>, card: Option<(Built, AnyElement)>) -> TourLayer {
        let (built, card) = card.unzip();
        TourLayer { view, built, card }
    }
}

struct LayerFrame {
    ring: Option<(Bounds<Pixels>, f32)>,
    card: bool,
}

impl Element for TourLayer {
    type RequestLayoutState = Option<LayoutId>;
    type PrepaintState = LayerFrame;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Option<LayoutId>) {
        let card = self.card.as_mut().map(|c| c.request_layout(window, cx));
        let viewport = window.viewport_size();
        let mut style = Style::default();
        style.size.width = viewport.width.into();
        style.size.height = viewport.height.into();
        (window.request_layout(style, card, cx), card)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        card_layout: &mut Option<LayoutId>,
        window: &mut Window,
        cx: &mut App,
    ) -> LayerFrame {
        let id = window.window_handle().window_id();
        let shown = anchor::take(id);
        let laid = card_layout.map(|l| window.layout_bounds(l));
        let viewport = window.viewport_size();
        let now = anim::now();
        let built = self.built;
        let followed = self.view.update(cx, |tour, _| {
            tour.follow(shown, built, laid.map(|b| b.size), viewport, now)
        });
        let mut card = false;
        if let (Some(element), Some(laid), Some(at)) = (self.card.as_mut(), laid, followed.card_at)
        {
            window.with_element_offset(at - laid.origin, |window| element.prepaint(window, cx));
            card = true;
        }
        anim::keep_going(followed.moving || followed.again, window);
        LayerFrame {
            ring: followed.ring,
            card,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Option<LayoutId>,
        frame: &mut LayerFrame,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some((ring, corner)) = frame.ring {
            // The ring lies over the control itself, so it is the uniform
            // line glass draws over anything that is not one flat colour.
            let palette = Theme::of(window, cx).palette;
            let state = self.view.read(cx).glass;
            let now = anim::now();
            let spec = Spec::new(Tone::Accent, corner).ground(Ground::Uneven);
            let look = spec.look(&state, now, palette);
            glass::paint_rim(ring, corner, &look, Ground::Uneven, window, cx);
            glass::request_frames(&state, now, window, cx);
        }
        if frame.card
            && let Some(card) = self.card.as_mut()
        {
            card.paint(window, cx);
        }
    }
}
