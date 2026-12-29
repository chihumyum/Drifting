//! Choosing one of several (components.md, 「多选一」「Dock 药丸」;
//! materials.md, 「同族选中的水波」).
//!
//! - [`Segmented`] (the 0.1 client's `GlassSlider`, the choose-one; not the
//!   number slider, which is [`Range`](super::Range)): words side by side,
//!   no track; each option is a hidden-at-rest glass box with hover bleed and
//!   40ms press feedback, and changing the selection peels the highlight off
//!   the old option and sweeps a fast glass wave (`motion::wave::duration`)
//!   to the new one. A sidebar's Panel Tabs use the structure face
//!   (`.panel_tabs()`) and report clicks on the selected tab too
//!   (`.report_selected()`).
//! - [`PillGroup`]: glass pills (a resting line, flowing under the pointer)
//!   in the colour of what each opens, its name in the structure face, on
//!   enough of the ground they lie on for a name to be read over a text
//!   ([`PILL_COVER`]). They pass the selection between them as a wave: the
//!   selected bleed travels from the old pill to the new one as one band of
//!   water, a little longer for each pill it crosses, wider and fainter
//!   mid-way with softer edges; the new pill keeps its resting line until the
//!   band lands, then its own bleed comes in as the band fades. (Colour and
//!   wave were gone for a day; the author, 2026-12-27: 「看起来有点单调，是不
//!   是可以把颜色也加回来？……把波动也加回来吧。改为让移动端底部的药丸对齐桌面
//!   端吧」. A phone's row of open papers draws its own pills and has the same
//!   wave between them, [`PillWave`].) Picked
//!   up, a pill's still copy follows the hand on the weighted spring while the others make
//!   way on the same spring; taken a row's height away its slot closes; on
//!   the drop every pill springs from where it was shown into its new place
//!   (workspace.md, 「拖拽排序有重量」; the geometry is [`super::reorder`]).

use std::{collections::HashMap, rc::Rc, time::Instant};

use gpui::{
    AnyElement, App, AppContext as _, Bounds, Div, ElementId, Entity, InteractiveElement,
    IntoElement, ParentElement, Pixels, RenderOnce, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Window, canvas, div, prelude::FluentBuilder as _, px,
};

use super::reorder::{self, Slide, Slot};
use crate::{
    anim,
    fonts::Role,
    glass::{self, DENSE, Ground, Kind, Look, Mode, Spec, Tone},
    sand::{self, KindMark},
    style::DrStyled,
    theme::Theme,
    tokens::{Palette, Rgb, glass as g, motion},
    touch::pill,
};

type OnSelect = super::OnIndex;
/// A band of glass: (a0, a1, b0, b1) in window x.
type Band = (f32, f32, f32, f32);

/// Where each item was laid out last frame, and how the chosen one moved.
pub struct ChoiceState {
    selected: usize,
    rects: Vec<Option<Bounds<Pixels>>>,
    from: Option<(f32, f32)>,
    start: Option<Instant>,
    crossed: u32,
    /// How long the wave takes to cross and to settle.
    pace: motion::wave::Pace,
    /// Who the selected pill is: a pill that only moved (a drag reordered
    /// the row) sends no wave.
    selected_key: Option<ElementId>,
    /// Who each pill is, in order.
    keys: Vec<ElementId>,
    /// Each pill's words at their own width (a dock pill grows to it).
    natural: Vec<Option<f32>>,
    /// How far each pill of a row that rests is named there, by who they are.
    named: HashMap<ElementId, anim::Tween>,
    /// The pill in the hand, while it is.
    drag: Option<Session>,
    /// Pills making way or landing, by who they are.
    slides: HashMap<ElementId, Slide>,
    reveal: Option<RevealMode>,
    scroll_anim: Option<ScrollAnim>,
    /// `reveal_in` scroll offset captured when selection changed, and the
    /// live offset this frame, so the peel-off glass wave stays anchored to
    /// the old tab while the strip glides.
    from_scroll_x: f32,
    cur_scroll_x: f32,
}

#[derive(Clone, Copy)]
enum RevealMode {
    Snap,
    Smooth,
}

struct ScrollAnim {
    tween: anim::Tween,
    last_x: f32,
}

/// A pill picked up from the row.
struct Session {
    from: usize,
    /// Where it would land now.
    to: usize,
    /// Where on the pill the hand took it.
    grab: (f32, f32),
    /// The pointer and the row (x, y, width, height), last seen.
    pointer: (f32, f32),
    row: (f32, f32, f32, f32),
    /// The slots as they were when it was picked up, from the row's start.
    slots: Vec<Slot>,
    keys: Vec<ElementId>,
    /// The row's top, in the window.
    top: f32,
    inside: bool,
    ghost: Entity<DraggedPill>,
}

impl ChoiceState {
    fn new(selected: usize, n: usize) -> ChoiceState {
        ChoiceState {
            selected,
            rects: vec![None; n],
            from: None,
            start: None,
            crossed: 0,
            pace: motion::wave::TABS,
            selected_key: None,
            keys: Vec::new(),
            natural: vec![None; n],
            named: HashMap::new(),
            drag: None,
            slides: HashMap::new(),
            reveal: Some(RevealMode::Snap),
            scroll_anim: None,
            from_scroll_x: 0.0,
            cur_scroll_x: 0.0,
        }
    }

    /// Where a pill is shown now, relative to where it is laid out.
    fn offset(&self, key: &ElementId, now: Instant) -> (f32, f32) {
        self.slides.get(key).map_or((0.0, 0.0), |s| s.value(now))
    }

    fn slide_to(&mut self, key: &ElementId, to: (f32, f32), now: Instant) {
        self.slides
            .entry(key.clone())
            .or_insert_with(|| Slide::still((0.0, 0.0), now))
            .retarget(to, now);
    }

    /// The hand took pill `from` at `grab` inside it.
    fn pick_up(
        &mut self,
        from: usize,
        grab: (f32, f32),
        pointer: (f32, f32),
        ghost: Entity<DraggedPill>,
        now: Instant,
    ) {
        let laid: Vec<Option<(f32, f32, f32)>> = (0..self.rects.len())
            .map(|i| {
                let b = self.rects[i]?;
                let (dx, dy) = self.keys.get(i).map_or((0.0, 0.0), |k| self.offset(k, now));
                Some((
                    f32::from(b.origin.x) - dx,
                    f32::from(b.origin.y) - dy,
                    f32::from(b.size.width),
                ))
            })
            .collect();
        let Some(Some((x0, y0, _))) = laid.first().copied() else {
            return;
        };
        let n = laid.len();
        let mut slots = Vec::with_capacity(n);
        for i in 0..n {
            let (x, _, w) = laid[i].unwrap_or((x0, y0, 0.0));
            let next = laid.get(i + 1).copied().flatten().map(|l| l.0);
            let width = next.map_or(w + PILL_GAP, |nx| nx - x);
            slots.push((x - x0, width));
        }
        let width: f32 = slots.iter().map(|s| s.1).sum();
        self.drag = Some(Session {
            from,
            to: from,
            grab,
            pointer,
            row: (x0, y0, width - PILL_GAP, g::PILL_HEIGHT),
            slots,
            keys: self.keys.clone(),
            top: y0,
            inside: true,
            ghost,
        });
    }

    /// The hand moved over the window, with the row at `row`.
    fn drag_to(&mut self, pointer: (f32, f32), row: (f32, f32, f32, f32), now: Instant) {
        let Some(d) = self.drag.as_mut() else {
            return;
        };
        d.pointer = pointer;
        d.row = row;
        d.inside = reorder::is_inside(row, pointer);
        // Over the row the others open a slot where the pill would land; far
        // from it the pill's own slot closes; in between nothing moves.
        let offsets = if d.inside {
            let p = reorder::project(&d.slots, d.from, pointer.0 - row.0 - d.grab.0);
            d.to = p.to;
            Some(p.offsets)
        } else {
            d.to = d.from;
            reorder::is_far(row, pointer).then(|| reorder::closed(&d.slots, d.from))
        };
        if let Some(offsets) = offsets {
            let keys = d.keys.clone();
            for (i, key) in keys.iter().enumerate() {
                self.slide_to(key, (offsets[i], 0.0), now);
            }
        }
    }

    /// The drag ended (dropped on the row, or anywhere else): every pill
    /// springs from where it was shown into its place with `from` at `to`,
    /// the picked-up one from where its copy in the hand had got to.
    fn land(&mut self, d: Session, to: usize, cx: &App, now: Instant) {
        let starts = reorder::starts_after(&d.slots, d.from, to);
        let lag = d.ghost.read(cx).lag;
        for (i, key) in d.keys.iter().enumerate() {
            let from = if i == d.from {
                let x = d.pointer.0 - d.grab.0 + lag.x;
                let y = d.pointer.1 - d.grab.1 + lag.y;
                (x - (d.row.0 + starts[i]), y - d.top)
            } else {
                let shown = d.slots[i].0 + self.offset(key, now).0;
                (shown - starts[i], 0.0)
            };
            self.slides.insert(key.clone(), Slide::home_from(from, now));
        }
    }

    fn rect(&self, i: usize) -> Option<(f32, f32)> {
        self.rects
            .get(i)
            .copied()
            .flatten()
            .map(|b| (f32::from(b.origin.x), f32::from(b.size.width)))
    }
}

fn use_choice(
    id: &ElementId,
    selected: usize,
    n: usize,
    window: &mut Window,
    cx: &mut App,
) -> Entity<ChoiceState> {
    window.use_keyed_state(crate::style::child_id(&id.clone(), "choice"), cx, |_, _| {
        ChoiceState::new(selected, n)
    })
}

/// Records an item's bounds during prepaint.
fn measure(state: Entity<ChoiceState>, i: usize) -> impl IntoElement {
    canvas(
        move |bounds, _, cx| {
            state.update(cx, |s, _| {
                if let Some(slot) = s.rects.get_mut(i) {
                    *slot = Some(bounds);
                }
            });
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// How far clear of the row's edge an item brought into view stands.
pub const REVEAL_MARGIN: f32 = 8.0;

/// How much breathing room to keep beside a selected tab near a scrollable
/// strip's edge so adjacent overflowed tabs peek into view (2026-12-09).
pub const REVEAL_PEEK: f32 = 56.0;

/// Computes the horizontal scroll offset needed to keep `item` in view inside
/// `[view_left, view_right]` while leaving enough room beside an edge-adjacent
/// item to reveal overflowed neighbors when more content exists on that side.
pub(crate) fn reveal_x_offset(
    view_left: f32,
    view_right: f32,
    item_left: f32,
    item_right: f32,
    current_x: f32,
    max_scroll_x: f32,
) -> Option<f32> {
    let view_w = view_right - view_left;
    if view_w <= 0.0 {
        return None;
    }
    let least = -max_scroll_x.max(0.0);
    let item_w = (item_right - item_left).max(0.0);
    // Cap edge lookahead at half the spare strip width so selecting a wide
    // item never alternates back and forth between the two edges.
    let peek = REVEAL_PEEK.min(((view_w - item_w) * 0.5).max(REVEAL_MARGIN));
    let before = item_left - view_left;
    let past = item_right - view_right;
    let mut x = current_x;
    if before < 0.0 || (before < peek && current_x < -0.5) {
        let want = if current_x < -0.5 {
            peek
        } else {
            REVEAL_MARGIN
        };
        x -= before - want;
    } else if past > 0.0 || (past > -peek && current_x > least + 0.5) {
        let want = if current_x > least + 0.5 {
            peek
        } else {
            REVEAL_MARGIN
        };
        x -= past + want;
    }
    let x = x.clamp(least, 0.0);
    ((x - current_x).abs() > 0.5).then_some(x)
}

/// Scrolls `scroll` sideways so `item` (where it is drawn this frame, in the
/// window) lies inside the scrolled box and shifts edge-adjacent selections
/// far enough inward to expose overflowed neighbors where there is room. True
/// if it moved: the new offset shows from the next frame on. Nothing happens
/// before the box has been laid out.
pub fn reveal_x(scroll: &gpui::ScrollHandle, item: Bounds<Pixels>) -> bool {
    let Some(x) = reveal_x_at(scroll, item, 0.0, 0.0) else {
        return false;
    };
    scroll.set_offset(gpui::point(px(x), scroll.offset().y));
    true
}

/// Where [`reveal_x`] scrolls to, if anywhere, in a box whose ends lie under
/// something: clear of the first `before` and the last `after` of it.
pub(super) fn reveal_x_at(
    scroll: &gpui::ScrollHandle,
    item: Bounds<Pixels>,
    before: f32,
    after: f32,
) -> Option<f32> {
    let view = scroll.bounds();
    reveal_x_offset(
        f32::from(view.left()) + before,
        f32::from(view.right()) - after,
        f32::from(item.left()),
        f32::from(item.right()),
        f32::from(scroll.offset().x),
        f32::from(scroll.max_offset().x),
    )
}

fn clamp_scroll_x(x: f32, max_x: f32) -> f32 {
    x.clamp(-max_x.max(0.0), 0.0)
}

fn reveal_here(state: Entity<ChoiceState>, scroll: gpui::ScrollHandle) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            if state.read(cx).reveal.is_none() || scroll.bounds().size.width <= px(0.0) {
                return;
            }
            let view = scroll.bounds();
            let off = scroll.offset();
            let cur_x = f32::from(off.x);
            let target = reveal_x_offset(
                f32::from(view.left()),
                f32::from(view.right()),
                f32::from(bounds.left()),
                f32::from(bounds.right()),
                cur_x,
                f32::from(scroll.max_offset().x),
            );
            let request_frame = state.update(cx, |s, _| {
                let Some(mode) = s.reveal.take() else {
                    return false;
                };
                match (target, mode) {
                    (None, _) => {
                        s.scroll_anim = None;
                        false
                    }
                    (Some(target_x), RevealMode::Snap) => {
                        scroll.set_offset(gpui::point(px(target_x), off.y));
                        s.scroll_anim = None;
                        s.cur_scroll_x = target_x;
                        true
                    }
                    (Some(target_x), RevealMode::Smooth) => {
                        s.scroll_anim = Some(ScrollAnim {
                            tween: anim::Tween {
                                from: cur_x,
                                to: target_x,
                                start: anim::now(),
                                duration: s.pace.duration(s.crossed),
                                easing: motion::Easing::EASE_OUT,
                            },
                            last_x: cur_x,
                        });
                        true
                    }
                }
            });
            if request_frame {
                window.request_animation_frame();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// Before and after an option's words.
const PAD_X: f32 = 10.0;

#[derive(IntoElement)]
pub struct Segmented {
    id: ElementId,
    options: Vec<SharedString>,
    selected: usize,
    disabled: bool,
    on_change: Option<OnSelect>,
    report_selected: bool,
    font: Role,
    text_size: Option<f32>,
    faint: Vec<usize>,
    pad_x: f32,
    less: f32,
    keyboard: Option<usize>,
    wrap: Option<(usize, WrapOption)>,
    reveal_in: Option<gpui::ScrollHandle>,
    keys: Vec<SharedString>,
    close: Option<Closable>,
    named: Option<SharedString>,
}

/// The options that can be closed ([`Segmented::closable`]).
struct Closable {
    from: usize,
    label: SharedString,
    on_close: OnSelect,
}

/// What [`Segmented::wrap_option`] puts round an option.
type WrapOption = Box<dyn FnOnce(AnyElement) -> AnyElement>;

impl Segmented {
    pub fn new(
        id: impl Into<ElementId>,
        options: impl IntoIterator<Item = impl Into<SharedString>>,
        selected: usize,
    ) -> Segmented {
        Segmented {
            id: id.into(),
            options: options.into_iter().map(Into::into).collect(),
            selected,
            disabled: false,
            on_change: None,
            report_selected: false,
            font: Role::Ui,
            text_size: None,
            faint: Vec::new(),
            pad_x: PAD_X,
            less: 0.0,
            keyboard: None,
            wrap: None,
            reveal_in: None,
            keys: Vec::new(),
            close: None,
            named: None,
        }
    }

    /// What is chosen here, for a screen reader.
    pub fn named(mut self, name: impl Into<SharedString>) -> Self {
        self.named = Some(name.into());
        self
    }

    /// How wide `options` are side by side, for a place that has only so
    /// much room for them.
    pub fn width_of(options: &[SharedString], window: &Window, cx: &App) -> f32 {
        let s = Theme::of(window, cx).scale;
        let text = window.text_system();
        options
            .iter()
            .map(|words| {
                let run = gpui::TextRun {
                    len: words.len(),
                    font: Role::Ui.font(crate::fonts::weight::REGULAR),
                    color: gpui::black(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let line = text.shape_line(words.clone(), px(s.secondary), &[run], None);
                f32::from(line.width()) + 2.0 * PAD_X
            })
            .sum()
    }

    /// Who each option is, where two could share their words (two open
    /// pages with one name): the option's id and debug selector are made of
    /// its key instead of its words.
    pub fn keys(mut self, keys: impl IntoIterator<Item = impl Into<SharedString>>) -> Self {
        self.keys = keys.into_iter().map(Into::into).collect();
        self
    }

    /// The options from `from` on are things the author opened: each has a
    /// small × after its words, named `label`, and a middle click closes it
    /// too. `on_close` gets the option's index.
    pub fn closable(
        mut self,
        from: usize,
        label: impl Into<SharedString>,
        on_close: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.close = Some(Closable {
            from,
            label: label.into(),
            on_close: Rc::new(on_close),
        });
        self
    }

    /// Hands option `index`, as drawn, to `wrap` and draws what it returns
    /// in its place: something that marks one option without a box of its
    /// own (the workspace tour's anchor on the right sidebar's Agent tab).
    /// What `wrap` returns lays out in the option's place.
    pub fn wrap_option(
        mut self,
        index: usize,
        wrap: impl FnOnce(AnyElement) -> AnyElement + 'static,
    ) -> Self {
        self.wrap = Some((index, Box::new(wrap)));
        self
    }

    /// The keyboard is on option `index` (KB: a left-column Tab the keyboard
    /// walks): a still, thin ring round it, the resting selection of the
    /// design system, over the chosen option too (the prototype's
    /// `.tabs .tb.kb`), so the row shows where the keyboard is. The option
    /// has the debug selector `{id}-keyboard`, the ring `{id}-keyboard-ring`.
    pub fn keyboard(mut self, index: Option<usize>) -> Self {
        self.keyboard = index;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Draws the options at these indices faded (still selectable): what
    /// they stand for is not there now (a left-column Tab whose mount is
    /// gone).
    pub fn faint(mut self, options: impl IntoIterator<Item = usize>) -> Self {
        self.faint = options.into_iter().collect();
        self
    }

    /// Called with the chosen index when the author picks another.
    pub fn on_change(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }

    /// A side column's Panel Tabs, the left column's and the right's alike:
    /// words are in the structure face and selection travels on the fast glass
    /// wave with per-tab press feedback.
    pub fn panel_tabs(self) -> Self {
        self.font(Role::Structure)
    }

    /// A click on the chosen word calls `on_change` too, with its own
    /// index (a sidebar half's selected tab closes the half).
    pub fn report_selected(mut self) -> Self {
        self.report_selected = true;
        self
    }

    /// The words' face: places (Panel Tabs, the Super View switch) are in
    /// the structure face; choices of a mode stay in the interface face.
    pub fn font(mut self, role: Role) -> Self {
        self.font = role;
        self
    }

    /// The words' size in px (default: the secondary size). Panel Tabs use
    /// `scale.label`.
    pub fn text_size(mut self, px: f32) -> Self {
        self.text_size = Some(px);
        self
    }

    /// Horizontal padding inside each option (default: 10px).
    pub fn pad_x(mut self, px: f32) -> Self {
        self.pad_x = px;
        self
    }

    /// Drawn `px` shorter than a control (the left column's Tabs at the
    /// denser 界面紧凑度, r1206).
    pub fn shorter(mut self, px: f32) -> Self {
        self.less = px;
        self
    }

    /// The options lie in a row that scrolls sideways under `scroll` (a
    /// left-column Tab row too long for the column): the chosen one is
    /// brought into view when first drawn and whenever the choice changes,
    /// by a click, the keyboard or the owner (the author, 2026-12-06: 「药丸
    /// 行也不会定位露出当前编辑器所在的药丸」).
    pub fn reveal_in(mut self, scroll: gpui::ScrollHandle) -> Self {
        self.reveal_in = Some(scroll);
        self
    }
}

impl RenderOnce for Segmented {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let s = theme.scale;
        let n = self.options.len();
        let state = use_choice(&self.id, self.selected, n, window, cx);
        let selected = self.selected;
        let reduce = theme.reduce_motion;
        let now = anim::now();
        let mut keep_scrolling = false;
        state.update(cx, |st, _| {
            st.rects.resize(n, None);
            if st.selected != selected {
                st.from = if reduce { None } else { st.rect(st.selected) };
                st.crossed = (st.selected as i64 - selected as i64).unsigned_abs() as u32;
                st.start = (!reduce).then_some(now);
                st.selected = selected;
                st.reveal = Some(if reduce {
                    RevealMode::Snap
                } else {
                    RevealMode::Smooth
                });
                if let Some(scroll) = &self.reveal_in {
                    st.from_scroll_x = f32::from(scroll.offset().x);
                }
            }
            if let Some(scroll) = &self.reveal_in {
                let off = scroll.offset();
                let cur_x = f32::from(off.x);
                let max_x = f32::from(scroll.max_offset().x);
                st.cur_scroll_x = cur_x;
                if st.reveal.is_none()
                    && let Some(anim) = st.scroll_anim.as_mut()
                {
                    if reduce {
                        let target = clamp_scroll_x(anim.tween.to, max_x);
                        scroll.set_offset(gpui::point(px(target), off.y));
                        st.cur_scroll_x = target;
                        st.scroll_anim = None;
                    } else if (cur_x - anim.last_x).abs() > 0.5 {
                        st.scroll_anim = None;
                    } else {
                        let next_x = clamp_scroll_x(anim.tween.value(now), max_x);
                        scroll.set_offset(gpui::point(px(next_x), off.y));
                        anim.last_x = next_x;
                        st.cur_scroll_x = next_x;
                        if anim.tween.settled(now) {
                            st.scroll_anim = None;
                        } else {
                            keep_scrolling = true;
                        }
                    }
                }
            }
        });
        anim::keep_going(keep_scrolling, window);
        let travelling = band_at(state.read(cx), now).is_some_and(|(_, _, t)| t);
        let height = s.control_height - 4.0 - self.less;
        let row_selector = self.id.clone();
        let mut row = div()
            .id(self.id.clone())
            .debug_selector(move || row_selector.to_string())
            .role(gpui::Role::RadioGroup)
            .when_some(self.named, |el, name| el.aria_label(name))
            .relative()
            .h(px(height))
            .flex()
            .flex_row()
            .flex_none()
            .items_stretch()
            .font_role(self.font)
            .type_px(self.text_size.unwrap_or(s.secondary), s.line_body);
        if self.reveal_in.is_some() {
            let scroll_state = state.clone();
            row = row.on_scroll(move |_, _, cx| {
                if scroll_state.read(cx).scroll_anim.is_some() {
                    scroll_state.update(cx, |s, _| s.scroll_anim = None);
                }
            });
        }
        let disabled = self.disabled;
        let report_selected = self.report_selected;
        // Where Tab walks ([`crate::walk`]) the whole row is one stop: the
        // chosen option shows it, and the arrows choose another.
        let walks = crate::walk::walked() && !disabled && n > 0 && self.on_change.is_some();
        let at = selected.min(n.saturating_sub(1));
        let mut held = None;
        if walks {
            let focus =
                window.use_keyed_state(crate::style::child_id(&self.id, "stop"), cx, |_, cx| {
                    cx.focus_handle()
                });
            let focus = focus.read(cx).clone();
            held = crate::walk::keyboard_on(&focus, window).then_some(at);
            let choose = self.on_change.clone();
            row = row
                .track_focus(&crate::walk::held(&focus))
                .children(crate::walk::here(&focus, window))
                .on_key_down(move |e: &gpui::KeyDownEvent, window, cx| {
                    if e.keystroke.modifiers.modified() {
                        return;
                    }
                    let to = match e.keystroke.key.as_str() {
                        "left" | "up" => at.saturating_sub(1),
                        "right" | "down" => (at + 1).min(n - 1),
                        "home" => 0,
                        "end" => n - 1,
                        _ => return,
                    };
                    cx.stop_propagation();
                    if to != selected
                        && let Some(choose) = &choose
                    {
                        choose(to, window, cx);
                    }
                });
        }
        let keyboard = self.keyboard.filter(|_| !disabled);
        let mut wrap = self.wrap;
        for (i, label) in self.options.into_iter().enumerate() {
            let on = i == selected;
            let lit = on && !travelling;
            let keyed = keyboard == Some(i);
            let keyed_selector = self.id.clone();
            let ink = match (disabled, on) {
                (true, true) => p.ink(3),
                (true, false) => p.ink(5),
                _ if self.faint.contains(&i) => p.ink(4),
                (false, true) => p.ink(1),
                (false, false) => p.ink(3),
            };
            let hover = p.ink(2).solid();
            let f = self
                .on_change
                .clone()
                .filter(|_| !disabled && (!on || report_selected));
            let clickable = f.is_some();
            let wrap_this = match wrap.take() {
                Some((at, f)) if at == i => Some(f),
                other => {
                    wrap = other;
                    None
                }
            };
            let name = self.keys.get(i).cloned().unwrap_or_else(|| label.clone());
            let option_id = crate::style::child_id(&self.id, name);
            let close = self
                .close
                .as_ref()
                .filter(|c| i >= c.from && !disabled)
                .map(|c| (option_id.clone(), c.label.clone(), c.on_close.clone()));
            let option_selector = option_id.clone();
            let spec = Spec::new(Tone::Clear, 0.0).origin(glass::SAMPLE_ORIGINS[i % 4]);
            let spec = if lit { spec.filled(p.page) } else { spec };
            let band_state = state.clone();
            let band = canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    let now = anim::now();
                    let st = band_state.read(cx);
                    let Some((band, k, _)) = band_at(st, now) else {
                        return;
                    };
                    let group_x = st
                        .rect(0)
                        .map(|(x, _)| x)
                        .unwrap_or(f32::from(bounds.origin.x));
                    let scroll_dx = st.cur_scroll_x - st.from_scroll_x;
                    let travelled = st
                        .from
                        .map(|(fx, _)| (band.1 - (fx + scroll_dx)).abs() * 1.2)
                        .unwrap_or(0.0);
                    let rel = f32::from(bounds.origin.x) - group_x;
                    let look = Look {
                        origin: (travelled - rel, -46.0),
                        bleed_lift: p.bleed_lift,
                        ..Look::new(p.glass_clear, DENSE)
                    };
                    glass::paint_band(bounds, 0.0, &look, Ground::Uneven, band, k, window, cx);
                    window.request_animation_frame();
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full();
            let option = glass::glass_box(
                option_id,
                Kind::Hidden,
                Mode {
                    disabled,
                    ..Mode::default()
                },
                lit,
                spec,
                window,
                cx,
            )
            .debug_selector(move || option_selector.to_string())
            .relative()
            .px(px(self.pad_x))
            .flex()
            .items_center()
            .when(lit, |el| el.bg(p.page.solid()))
            .text_color(ink.solid())
            .when(!on && !disabled, |el| {
                el.hover(move |st| st.text_color(hover))
            })
            .when(clickable, |el| el.cursor_pointer())
            .role(gpui::Role::RadioButton)
            .aria_label(label.clone())
            .aria_selected(on)
            .when(keyed, |el| {
                el.debug_selector(move || format!("{keyed_selector}-keyboard"))
            })
            .when(keyed, |el| {
                let outside = match glass::current_ground() {
                    Some(Ground::Flat { inside, .. }) => inside,
                    _ => p.desk,
                };
                let inside = if lit { p.page } else { outside };
                let ring_selector = self.id.clone();
                el.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .debug_selector(move || format!("{ring_selector}-keyboard-ring"))
                        .child(glass::held_layer(
                            glass::GlassState::held(
                                Kind::Hidden,
                                Mode::default(),
                                glass::Held::Selected,
                                0.0,
                            ),
                            Spec::new(Tone::Clear, 0.0)
                                .rim(super::cell::RING_RIM)
                                .ground(Ground::Flat { inside, outside }),
                            theme,
                        )),
                )
            })
            .when(held == Some(i), |el| {
                el.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .debug_selector(|| "keyboard-here".into())
                        .child(crate::walk::mark(&self.id, 0.0, on, window, cx)),
                )
            })
            .child(measure(state.clone(), i))
            .when(!disabled && theme.touch(), |el| {
                el.child(crate::touch::reach())
            })
            .child(band)
            .when_some(self.reveal_in.clone().filter(|_| on), |el, scroll| {
                el.child(reveal_here(state.clone(), scroll))
            })
            .child(label)
            .when_some(close, |el, (id, label, on_close)| {
                let by_middle = on_close.clone();
                let id = crate::style::child_id(&id, "close");
                let selector = id.clone();
                el.gap(px(3.0))
                    .pr(px((self.pad_x - 6.0).max(0.0)))
                    .on_mouse_up(gpui::MouseButton::Middle, move |_, w, cx| {
                        by_middle(i, w, cx)
                    })
                    .child(
                        div()
                            .id(id)
                            .debug_selector(move || selector.to_string())
                            .role(gpui::Role::Button)
                            .aria_label(label)
                            .flex_none()
                            .size(px(16.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .hover(|st| st.bg(p.wash_active()))
                            .on_click(move |_, w, cx| {
                                cx.stop_propagation();
                                on_close(i, w, cx);
                            })
                            .child(sand::icon(sand::Icon::Close, 9.0, p.ink(3).solid())),
                    )
            })
            .when_some(f, |el, f| el.on_click(move |_, w, cx| f(i, w, cx)))
            .into_any_element();
            row = row.child(match wrap_this {
                Some(f) => f(option),
                None => option,
            });
        }
        row
    }
}

/// One pill of a [`PillGroup`].
#[derive(Clone)]
pub struct Pill {
    pub label: SharedString,
    pub mark: Option<(sand::Kind, Option<Rgb>)>,
    pub tone: Tone,
    /// Who the pill is, when two could share a label (an open tab's key).
    pub key: Option<SharedString>,
    /// A preview: pale name, hollow mark.
    pub preview: bool,
    /// What it opens is taking long: it drifts on its own until it is there.
    pub loading: bool,
    /// What the pill holds instead of its mark and name (a split tab's two
    /// halves); the name still names it and its copy in the hand.
    pub content: Option<Content>,
    /// The round button it opens out of, and how far it has.
    opened: Option<(sand::Icon, f32)>,
    /// What stands in its place while the row rests.
    rest: Option<Rest>,
}

/// What a pill holds, for how far its row is whole: at 0 it rests, small.
type Content = Rc<dyn Fn(f32, &mut Window, &mut App) -> AnyElement>;

/// What stands in a pill's place while the row rests
/// ([`PillGroup::whole`]), unless it is the chosen one.
#[derive(Clone)]
pub(super) struct Rest {
    pub width: f32,
    /// Room before it, more than a mark has by itself.
    pub before: f32,
    /// How far the pill's mark is drawn out over its padding: the room its
    /// slot leaves clear beside what it shows.
    pub clear: f32,
    /// It is the pill's own mark and nothing else.
    pub plain: bool,
    /// Two marks, which are not where the pill has them.
    pub pair: bool,
    pub build: super::Build,
}

impl std::fmt::Debug for Pill {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pill")
            .field("label", &self.label)
            .field("mark", &self.mark)
            .field("key", &self.key)
            .field("preview", &self.preview)
            .field("loading", &self.loading)
            .field("content", &self.content.is_some())
            .finish()
    }
}

impl Pill {
    pub fn new(label: impl Into<SharedString>) -> Pill {
        Pill {
            label: label.into(),
            mark: None,
            tone: Tone::Clear,
            key: None,
            preview: false,
            loading: false,
            content: None,
            opened: None,
            rest: None,
        }
    }

    /// What stands in its place while the row rests.
    pub(super) fn rest(mut self, rest: Rest) -> Pill {
        self.rest = Some(rest);
        self
    }

    /// The pill opens out of a round button with `icon` (a row's `+`): at
    /// `t` 0 it is as wide as the button and shows its icon, at 1 it is
    /// itself.
    pub fn out_of(mut self, icon: sand::Icon, t: f32) -> Pill {
        self.opened = (t < 1.0).then_some((icon, t.max(0.0)));
        self
    }

    pub fn key(mut self, key: impl Into<SharedString>) -> Pill {
        self.key = Some(key.into());
        self
    }

    pub fn preview(mut self, preview: bool) -> Pill {
        self.preview = preview;
        self
    }

    pub fn loading(mut self, loading: bool) -> Pill {
        self.loading = loading;
        self
    }

    /// Draw `build` inside the pill instead of the mark and name. It is told
    /// how far the row is whole: at 0 the pill is as small as it rests.
    pub fn content(
        mut self,
        build: impl Fn(f32, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Pill {
        self.content = Some(Rc::new(build));
        self
    }

    fn id_in(&self, group: &ElementId) -> ElementId {
        crate::style::child_id(
            group,
            self.key.clone().unwrap_or_else(|| self.label.clone()),
        )
    }

    /// The mark and the name, as a pill shows them.
    /// `phone`: as the open papers' pills at a phone's foot are, a long name
    /// cut at the same width.
    fn face(&self, id: &ElementId, theme: &Theme, window: &Window) -> impl IntoElement + use<> {
        let (p, phone) = (theme.palette, theme.touch());
        let mark = self.mark.map(|(kind, color)| {
            let mark = KindMark::new(crate::style::child_id(id, "mark"), kind).hollow(self.preview);
            let mark = match color {
                Some(c) => mark.color(c),
                None => mark,
            };
            // What it shows stands in from the edge as the name does.
            let clear = (sand::MARK_SLOT - kind.ink_width(self.preview)) / 2.0;
            div().flex_none().mx(px(-clear)).child(mark)
        });
        const NAME: f32 = pill::MAX - 2.0 * pill::SIDE - sand::MARK_SLOT - pill::GAP;
        let cut = phone.then(|| pill::name_width(&self.label, theme.scale.body, NAME, window));
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(if phone { pill::GAP } else { MARK_GAP }))
            .children(mark)
            .child(
                div()
                    .whitespace_nowrap()
                    // A little over: a name is not cut by a fraction.
                    .when_some(cut, |el, w| el.w(px(w + 1.0)).mr(px(-1.0)).truncate())
                    .when(self.preview, |el| el.text_color(p.ink(3).solid()))
                    .child(self.label.clone()),
            )
    }

    /// Its kind mark, and the glass in the mark's colour.
    pub fn mark(mut self, kind: sand::Kind, color: Option<Rgb>) -> Pill {
        self.mark = Some((kind, color));
        if let Some(color) = color {
            self.tone = Tone::Color(color);
        }
        self
    }
}

/// Something done to each pill's element: GPUI listeners the group itself
/// does not set (a double click, a middle click, a drop target).
type EachPill = Rc<dyn Fn(usize, &Pill, Stateful<Div>) -> Stateful<Div>>;

/// The space between two pills.
pub const PILL_GAP: f32 = 4.0;

/// Told when a pill is picked up (`true`) and when it is let go.
type OnLift = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// What `draggable` adds, for one payload type: each pill can be picked up,
/// and the row follows the hand and takes the drop.
#[derive(Clone)]
struct Drag {
    #[allow(clippy::type_complexity)]
    pill: Rc<
        dyn Fn(usize, &Pill, Entity<ChoiceState>, Option<OnLift>, Stateful<Div>) -> Stateful<Div>,
    >,
    #[allow(clippy::type_complexity)]
    row: Rc<dyn Fn(Entity<ChoiceState>, Option<OnLift>, Stateful<Div>) -> Stateful<Div>>,
}

#[derive(IntoElement)]
pub struct PillGroup {
    id: ElementId,
    pills: Vec<Pill>,
    selected: usize,
    on_change: Option<OnSelect>,
    drag: Option<Drag>,
    map_pill: Option<EachPill>,
    whole: Option<f32>,
    on_lift: Option<OnLift>,
    ground: Option<Rgb>,
    scroll: Option<gpui::ScrollHandle>,
}

impl PillGroup {
    pub fn new(id: impl Into<ElementId>, pills: Vec<Pill>, selected: usize) -> PillGroup {
        PillGroup {
            id: id.into(),
            pills,
            selected,
            on_change: None,
            drag: None,
            map_pill: None,
            whole: None,
            on_lift: None,
            ground: None,
            scroll: None,
        }
    }

    /// What the pills lie on, where that is not the desk: a pill covers what
    /// passes under it with this ([`PILL_COVER`]).
    pub fn ground(mut self, ground: Rgb) -> Self {
        self.ground = Some(ground);
        self
    }

    /// What scrolls the row: the wave leaves from where the old pill has
    /// gone to since.
    pub fn scrolled_by(mut self, scroll: &gpui::ScrollHandle) -> Self {
        self.scroll = Some(scroll.clone());
        self
    }

    /// Called with the chosen index when the author picks another.
    pub fn on_change(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }

    /// The pills can be picked up. The hand carries `payload(i)` (a GPUI
    /// drag value: anything else that takes `on_drop::<T>`, such as the
    /// paper's halves, can take it too), shown as a still copy of the pill
    /// that follows the pointer on the weighted spring ([`DraggedPill`]).
    /// Over the row the other pills make way where it would land; dropped
    /// there, `on_drop(payload, to)` gets the index it lands at (never its
    /// own). Dropped anywhere else it springs home and the owner hears
    /// nothing from the group.
    pub fn draggable<T: 'static>(
        mut self,
        payload: impl Fn(usize) -> T + 'static,
        on_drop: impl Fn(&T, usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        let on_drop = Rc::new(on_drop);
        let pill = Rc::new(
            move |i,
                  pill: &Pill,
                  state: Entity<ChoiceState>,
                  on_lift: Option<OnLift>,
                  el: Stateful<Div>| {
                let lifted = pill.clone();
                el.on_drag(payload(i), move |_, grab, window, cx| {
                    let at = window.mouse_position();
                    let pointer = (f32::from(at.x), f32::from(at.y));
                    let ghost = cx.new(|_| DraggedPill::new(lifted.clone(), at));
                    let held = ghost.clone();
                    state.update(cx, |s, _| {
                        let grab = (f32::from(grab.x), f32::from(grab.y));
                        s.pick_up(i, grab, pointer, held, anim::now());
                    });
                    if let Some(f) = &on_lift {
                        f(true, window, cx);
                    }
                    ghost
                })
            },
        );
        let row = Rc::new(
            move |state: Entity<ChoiceState>, on_lift: Option<OnLift>, el: Stateful<Div>| {
                let moving = state.clone();
                let on_drop = on_drop.clone();
                el.on_drag_move::<T>(move |e, _, cx| {
                    let b = e.bounds;
                    let row = (
                        f32::from(b.origin.x),
                        f32::from(b.origin.y),
                        f32::from(b.size.width),
                        f32::from(b.size.height),
                    );
                    let at = (f32::from(e.event.position.x), f32::from(e.event.position.y));
                    moving.update(cx, |s, _| s.drag_to(at, row, anim::now()));
                })
                .on_drop(move |value: &T, window, cx| {
                    let moved = state.update(cx, |s, cx| {
                        let d = s.drag.take()?;
                        let (from, to) = (d.from, if d.inside { d.to } else { d.from });
                        s.land(d, to, cx, anim::now());
                        Some((from, to))
                    });
                    if moved.is_some()
                        && let Some(f) = &on_lift
                    {
                        f(false, window, cx);
                    }
                    if let Some((from, to)) = moved
                        && from != to
                    {
                        on_drop(value, to, window, cx);
                    }
                })
            },
        );
        self.drag = Some(Drag { pill, row });
        self
    }

    /// How far the row is whole (the tab dock): at 0 it rests, the chosen
    /// pill small, by its name, and every other one as what it rests as
    /// (its mark); on the way each grows from that to its own width, its
    /// words come in last and the mark it grew from spreads away under the
    /// glass. Back is the same way.
    pub(super) fn whole(mut self, whole: f32) -> Self {
        self.whole = Some(whole);
        self
    }

    /// Told `true` when a pill is picked up and `false` when it is let go
    /// (dropped anywhere): a dock stays open while its pill is in the hand.
    pub fn on_lift(mut self, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_lift = Some(Rc::new(f));
        self
    }

    /// Adds to each pill's element (index, pill, element) what the group
    /// does not do itself: a double click that keeps a preview, a middle
    /// click that closes. Each call adds to the earlier ones, after them.
    /// (Until 2026-12-06 a later call replaced an earlier one: the shell's
    /// double click on a dock replaced the dock's own bringing of the open
    /// pill into view, which then never ran in the app.)
    pub fn map_pill(
        mut self,
        f: impl Fn(usize, &Pill, Stateful<Div>) -> Stateful<Div> + 'static,
    ) -> Self {
        let each: EachPill = match self.map_pill.take() {
            Some(earlier) => Rc::new(move |i, pill, el| f(i, pill, earlier(i, pill, el))),
            None => Rc::new(f),
        };
        self.map_pill = Some(each);
        self
    }
}

/// The pill in the hand: a still copy (paper fill, the selected rim, no
/// shadow) that follows the pointer on the weighted spring, a little
/// behind and never past it (workspace.md, 「拖拽排序有重量」).
pub struct DraggedPill {
    pill: Pill,
    /// Where the copy is, relative to the pointer, and how fast it moves.
    lag: gpui::Point<f32>,
    speed: gpui::Point<f32>,
    pointer: gpui::Point<Pixels>,
    last: Option<Instant>,
}

impl DraggedPill {
    pub fn new(pill: Pill, pointer: gpui::Point<Pixels>) -> DraggedPill {
        DraggedPill {
            pill,
            lag: gpui::Point::default(),
            speed: gpui::Point::default(),
            pointer,
            last: None,
        }
    }

    /// One step of the critically damped spring (stiffness
    /// `motion::SPRING_K`) toward the pointer: `lag` is how far behind the
    /// copy is.
    pub fn follow(lag: f32, speed: f32, dt: f32) -> (f32, f32) {
        let w = motion::SPRING_K.sqrt();
        let e = (-w * dt).exp();
        let c = speed + w * lag;
        ((lag + c * dt) * e, (speed - w * c * dt) * e)
    }
}

impl gpui::Render for DraggedPill {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let s = theme.scale;
        let now = anim::now();
        let pointer = window.mouse_position();
        // The pointer moved: the copy is that much further behind.
        let moved = pointer - self.pointer;
        self.pointer = pointer;
        self.lag.x -= f32::from(moved.x);
        self.lag.y -= f32::from(moved.y);
        let dt = self.last.map_or(0.0, |l| {
            now.saturating_duration_since(l).as_secs_f32().min(0.05)
        });
        self.last = Some(now);
        if theme.reduce_motion {
            self.lag = gpui::Point::default();
            self.speed = gpui::Point::default();
        } else {
            let (x, vx) = Self::follow(self.lag.x, self.speed.x, dt);
            let (y, vy) = Self::follow(self.lag.y, self.speed.y, dt);
            self.lag = gpui::point(x, y);
            self.speed = gpui::point(vx, vy);
        }
        let settled = self.lag.x.abs() < 0.25
            && self.lag.y.abs() < 0.25
            && self.speed.x.abs() < 1.0
            && self.speed.y.abs() < 1.0;
        anim::keep_going(!settled, window);
        // The copy floats over whatever is under the hand: its rim is the
        // flat line (nothing to cover its corners with); the paper under
        // its words is the copy's own rounded fill.
        let pill_h = theme.density.controls().round;
        let (before, after, words) = pill_measures(&theme);
        let lift = if theme.touch() {
            crate::touch::CARRY_LIFT
        } else {
            0.0
        };
        let spec = Spec::new(self.pill.tone, pill_h / 2.0).ground(Ground::Uneven);
        let rim = glass::held_layer(
            glass::GlassState::new(Kind::Rest, Mode::default(), true),
            spec,
            theme,
        );
        let id: ElementId = "dr-ui-dragged-pill".into();
        let face = match &self.pill.content {
            Some(build) => build(1.0, window, cx),
            None => self.pill.face(&id, &theme, window).into_any_element(),
        };
        glass::surface(
            Ground::flat(p.page),
            div()
                .relative()
                .left(px(self.lag.x))
                .top(px(self.lag.y - lift))
                .h(px(pill_h))
                .pl(px(before))
                .pr(px(after))
                .flex()
                .flex_row()
                .items_center()
                .rounded_full()
                .bg(p.page.solid())
                .font_role(Role::Structure)
                .type_px(words, s.line_body)
                .text_color(p.ink(1).solid())
                .child(rim)
                .child(face),
        )
    }
}

/// The band at `at`: (a0, a1, b0, b1) in window x and its strength, or
/// `None` once it has landed and faded.
fn band_at(s: &ChoiceState, at: Instant) -> Option<(Band, f32, bool)> {
    let travel = s.pace.duration(s.crossed);
    let start = s.start?;
    let (fx, fw) = s.from?;
    // The strip may have scrolled on since.
    let fx = fx + s.cur_scroll_x - s.from_scroll_x;
    let (tx, tw) = s.rect(s.selected)?;
    let elapsed = at.saturating_duration_since(start);
    let (center, width, edge, k, travelling) = if elapsed < travel {
        let e = motion::wave::ease(elapsed.as_secs_f32() / travel.as_secs_f32());
        let mid = (std::f32::consts::PI * e).sin();
        let center = (fx + fw / 2.0) + ((tx + tw / 2.0) - (fx + fw / 2.0)) * e;
        let width = (fw + (tw - fw) * e) * (1.0 + (motion::wave::WIDEN - 1.0) * mid);
        let edge =
            motion::wave::EDGE_FROM + (motion::wave::EDGE_TO - motion::wave::EDGE_FROM) * mid;
        (center, width, edge, 1.0 - motion::wave::FADE * mid, true)
    } else {
        let settle = (elapsed - travel).as_secs_f32() / s.pace.settle.as_secs_f32();
        if settle >= 1.0 {
            return None;
        }
        (
            tx + tw / 2.0,
            tw,
            motion::wave::EDGE_FROM,
            1.0 - settle,
            false,
        )
    };
    let a1 = center - width / 2.0;
    let b0 = center + width / 2.0;
    Some(((a1 - edge, a1, b0, b0 + edge), k, travelling))
}

/// How much of its ground a pill lies on: what scrolls under a name shows
/// through only faintly (the author, 2026-12-27: 「药丸现在基本是透明背景，
/// 可读性有点差，应该增加一下它的不透明度吧」, and of 0.96: 「设的太高了，
/// 降一点」).
pub const PILL_COVER: f32 = 0.85;

/// The wave between the pills of a row, for this frame: [`PillGroup`]'s, and
/// of a row whose owner draws the pills itself.
pub struct PillWave {
    state: Entity<ChoiceState>,
    travelling: bool,
}

impl PillWave {
    /// `keys` are the pills in order, `selected` the chosen one's place, and
    /// `scroll` what the row is scrolled by.
    pub fn between(
        id: impl Into<ElementId>,
        keys: Vec<ElementId>,
        selected: Option<usize>,
        scroll: Option<&gpui::ScrollHandle>,
        window: &mut Window,
        cx: &mut App,
    ) -> PillWave {
        let n = keys.len();
        let selected = selected.unwrap_or(usize::MAX);
        let reduce = Theme::of(window, cx).reduce_motion;
        let state = use_choice(&id.into(), selected, n, window, cx);
        let now = anim::now();
        let along = scroll.map_or(0.0, |scroll| f32::from(scroll.offset().x));
        let travelling = state.update(cx, |st, _| {
            st.pace = motion::wave::PILLS;
            st.natural.resize(n, None);
            let key = keys.get(selected).cloned();
            let same = key.is_some() && st.selected_key == key;
            if !same && st.selected_key.is_some() && !reduce {
                // Where it was among the pills there were.
                st.from = st.rect(st.selected);
                st.crossed = st.selected.abs_diff(selected).min(n) as u32;
                st.start = Some(now);
                st.from_scroll_x = along;
            } else if !same || reduce {
                st.from = None;
                st.start = None;
            }
            st.rects.resize(n, None);
            st.selected = selected;
            st.selected_key = key;
            st.keys = keys;
            st.cur_scroll_x = along;
            band_at(st, now).is_some_and(|(_, _, travelling)| travelling)
        });
        PillWave { state, travelling }
    }

    /// Whether it is on its way: the chosen pill has its resting line until
    /// it is there.
    pub fn travelling(&self) -> bool {
        self.travelling
    }

    /// What of it passes over pill `i`, drawn over the pill's own glass.
    pub fn over(&self, i: usize, spec: Spec, p: &'static Palette) -> impl IntoElement + use<> {
        let (measured, state) = (self.state.clone(), self.state.clone());
        canvas(
            move |bounds, _, cx| {
                measured.update(cx, |s, _| {
                    if let Some(slot) = s.rects.get_mut(i) {
                        *slot = Some(bounds);
                    }
                });
            },
            move |bounds, _, window, cx| {
                let st = state.read(cx);
                let Some((band, k, _)) = band_at(st, anim::now()) else {
                    return;
                };
                let left = f32::from(bounds.origin.x);
                let first = st.rect(0).map_or(left, |(x, _)| x);
                let travelled = st.from.map_or(0.0, |(from, _)| (band.1 - from).abs() * 1.2);
                let look = Look {
                    origin: (travelled - (left - first), -46.0),
                    bleed_lift: p.bleed_lift,
                    ..Look::new(spec.tone.rgb(p), DENSE)
                };
                let ground = spec.resolve_ground(p);
                glass::paint_band(bounds, spec.radius, &look, ground, band, k, window, cx);
                window.request_animation_frame();
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }
}

impl RenderOnce for PillGroup {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let s = theme.scale;
        let size = theme.density.controls();
        let phone = theme.touch();
        let whole = self.whole.unwrap_or(1.0);
        let between = |small: f32, full: f32| small + (full - small) * whole;
        let pill_h = between(REST_HEIGHT, size.round);
        let (before, after, words) = pill_measures(&theme);
        let (before, after) = (between(REST_PAD, before), between(REST_PAD, after));
        let words = between(s.caption - 1.0, words);
        let n = self.pills.len();
        let selected = self.selected;
        let reduce = theme.reduce_motion;
        let keys: Vec<ElementId> = self.pills.iter().map(|p| p.id_in(&self.id)).collect();
        let wave = PillWave::between(
            self.id.clone(),
            keys.clone(),
            (selected < n).then_some(selected),
            self.scroll.as_ref(),
            window,
            cx,
        );
        let state = wave.state.clone();
        let cover = self.ground.unwrap_or(p.desk).alpha(PILL_COVER);
        let now = anim::now();
        let dragging = cx.has_active_drag();
        let (offsets, lifted, moving, natural, let_go) = state.update(cx, |st, cx| {
            // Let go anywhere but on the row: everything springs home.
            let let_go = !dragging && st.drag.is_some();
            if let_go && let Some(d) = st.drag.take() {
                let from = d.from;
                st.land(d, from, cx, now);
            }
            if reduce {
                st.slides.clear();
            }
            st.slides
                .retain(|_, sl| !(sl.settled(now) && sl.target() == (0.0, 0.0)));
            let offsets: Vec<(f32, f32)> = keys.iter().map(|k| st.offset(k, now)).collect();
            let lifted = st.drag.as_ref().and_then(|d| d.keys.get(d.from).cloned());
            let moving = st.slides.values().any(|sl| !sl.settled(now));
            (offsets, lifted, moving, st.natural.clone(), let_go)
        });
        if let_go && let Some(f) = &self.on_lift {
            f(false, window, cx);
        }
        anim::keep_going(moving, window);
        // How far each is a pill: all of them as far as the row is whole,
        // the chosen one wherever that is.
        let open: Vec<f32> = match self.whole {
            None => vec![1.0; n],
            Some(whole) => {
                let (open, naming) = state.update(cx, |st, _| {
                    let mut named = HashMap::with_capacity(n);
                    let mut naming = false;
                    let open = keys.iter().enumerate().map(|(i, key)| {
                        let to = if i == selected { 1.0 } else { 0.0 };
                        let still = || anim::Tween::still(to);
                        let mut one = st.named.remove(key).unwrap_or_else(still);
                        one.retarget_motion(to, now, motion::dock::GROW, reduce);
                        naming |= !one.settled(now);
                        let is = one.value(now);
                        named.insert(key.clone(), one);
                        is + (1.0 - is) * whole
                    });
                    let open = open.collect();
                    st.named = named;
                    (open, naming)
                });
                anim::keep_going(naming, window);
                open
            }
        };
        let mut row = div()
            .id(self.id.clone())
            .role(gpui::Role::TabList)
            .flex()
            .flex_row()
            .flex_none()
            .gap(px(if phone { pill::APART } else { PILL_GAP * whole }))
            .items_center();
        if let Some(drag) = &self.drag {
            row = (drag.row)(state.clone(), self.on_lift.clone(), row);
        }
        for (i, pill) in self.pills.into_iter().enumerate() {
            let on = i == selected;
            let pid = keys[i].clone();
            let spec = Spec::new(pill.tone, pill_h / 2.0)
                .origin(glass::SAMPLE_ORIGINS[i % 4])
                .ground(Ground::Uneven);
            let ink = p.ink(if on { 1 } else { 2 });
            let f = self.on_change.clone();
            let open = open[i];
            let face = (open > 0.0).then(|| match &pill.content {
                Some(build) => build(whole, window, cx),
                None => pill.face(&pid, &theme, window).into_any_element(),
            });
            // Growing: the words at their own width, measured, fading in
            // behind the glass as it widens; the mark it grew from spreading
            // away where the pill's own mark leads. Out of a round button the
            // same way, the button's icon going.
            let opacity = match (pill.opened, self.whole) {
                (Some((_, t)), _) => Some(t),
                (None, Some(_)) => Some(reorder::content_opacity(open)),
                (None, None) => None,
            };
            let (face, width, spread) = match opacity.filter(|_| face.is_some()) {
                Some(opacity) => {
                    let measured = state.clone();
                    let words = div()
                        .flex_none()
                        .relative()
                        .when(opacity < 1.0, |el| el.opacity(opacity))
                        .children(face)
                        .child(
                            canvas(
                                move |b, _, cx| {
                                    measured.update(cx, |st, _| {
                                        if let Some(slot) = st.natural.get_mut(i) {
                                            *slot = Some(f32::from(b.size.width));
                                        }
                                    })
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full(),
                        );
                    let own = natural[i].map(|w| before + w + after);
                    let (width, over) = match (pill.opened, &pill.rest) {
                        (Some((icon, t)), _) => {
                            let own = own.unwrap_or(pill_h);
                            let button = div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .size(px(pill_h))
                                .flex()
                                .items_center()
                                .justify_center()
                                .opacity(1.0 - t)
                                .child(sand::icon(icon, size.round_icon, p.ink(2).solid()));
                            (
                                Some(pill_h + (own - pill_h) * t),
                                Some(button.into_any_element()),
                            )
                        }
                        (None, Some(rest)) if open < 1.0 => {
                            let own = own.unwrap_or(rest.width);
                            // Its mark from where it rests to where it leads.
                            let from = (rest.width - sand::MARK_SLOT) / 2.0;
                            let leads = before - rest.clear;
                            let at = from + (leads - from) * open;
                            let over = match pill.mark {
                                Some((kind, color)) if rest.plain => div()
                                    .absolute()
                                    .top_0()
                                    .bottom_0()
                                    .left(px(at))
                                    .flex()
                                    .items_center()
                                    .child(leaving_mark((kind, color), pill.preview, open, p))
                                    .into_any_element(),
                                _ => div()
                                    .absolute()
                                    .top_0()
                                    .bottom_0()
                                    .left(px(at - from))
                                    .flex()
                                    .items_center()
                                    .opacity(if rest.pair {
                                        (1.0 - open / 0.6).max(0.0)
                                    } else {
                                        1.0 - opacity
                                    })
                                    .child((rest.build)(window, cx))
                                    .into_any_element(),
                            };
                            let width = rest.width + (own - rest.width) * open;
                            (Some(width), Some(over))
                        }
                        (None, _) => (None, None),
                    };
                    (Some(words.into_any_element()), width, over)
                }
                None => match &pill.rest {
                    Some(rest) if face.is_none() => {
                        let resting = (rest.build)(window, cx);
                        (None, Some(rest.width), Some(resting))
                    }
                    _ => (face, None, None),
                },
            };
            let (before, after) = if open > 0.0 {
                (before, after)
            } else {
                (0.0, 0.0)
            };
            let apart = pill.rest.as_ref().map_or(0.0, |rest| rest.before) * (1.0 - whole);
            let (dx, dy) = offsets[i];
            let glass = glass::use_state(
                pid.clone(),
                Kind::Rest,
                Mode {
                    loading: pill.loading,
                    ..Mode::default()
                },
                on && !wave.travelling(),
                theme,
                window,
                cx,
            );
            // What rests as its mark alone has nothing under it.
            let under = (open > 0.0).then(|| {
                div()
                    .absolute()
                    .inset_0()
                    .rounded_full()
                    .bg(cover)
                    .when(open < 1.0, |el| el.opacity(open))
                    .child(glass::layer(glass.clone(), spec, theme))
            });
            let el = glass::wire(
                div().id(pid.clone()).relative().children(under),
                &glass,
                true,
            )
            .when(apart > 0.0, |el| el.ml(px(apart)))
            .h(px(pill_h))
            .pl(px(before))
            .pr(px(after))
            .flex()
            .flex_row()
            .items_center()
            .rounded_full()
            .font_role(Role::Structure)
            .type_px(words, s.line_body)
            .text_color(ink.solid())
            .cursor_pointer()
            .when_some(width, |el, w| el.flex_none().w(px(w)).overflow_hidden())
            .when(dx != 0.0 || dy != 0.0, |el| el.left(px(dx)).top(px(dy)))
            // Its copy is in the hand; its slot stays.
            .when(lifted.as_ref() == Some(&pid), |el| el.opacity(0.0))
            .when(open > 0.0, |el| el.child(wave.over(i, spec, p)))
            .children(spread)
            .children(face)
            .role(gpui::Role::Tab)
            .aria_label(pill.label.clone())
            .aria_selected(on)
            .when_some(f, |el, f| el.on_click(move |_, w, cx| f(i, w, cx)));
            let el = match &self.drag {
                Some(drag) => (drag.pill)(i, &pill, state.clone(), self.on_lift.clone(), el),
                None => el,
            };
            let el = match &self.map_pill {
                Some(map) => map(i, &pill, el),
                None => el,
            };
            row = row.child(el);
        }
        row
    }
}

/// A pill's padding either side of what is in it, and from what its mark
/// shows to its words.
const PILL_PAD: f32 = 10.0;
const MARK_GAP: f32 = 8.0;

/// The chosen pill while the row rests: its height, and its padding.
pub(super) const REST_HEIGHT: f32 = 22.0;
const REST_PAD: f32 = 8.0;

/// A pill's room before and after what is in it, and how large its words are.
fn pill_measures(theme: &Theme) -> (f32, f32, f32) {
    if theme.touch() {
        (pill::SIDE, pill::SIDE, theme.scale.body)
    } else {
        (PILL_PAD, PILL_PAD, theme.scale.secondary)
    }
}

/// The mark a dock pill grows from, `t` of the way to gone: wider and taller
/// and fainter. At 0 it is as it rests.
pub(super) fn leaving_mark(
    (kind, color): (sand::Kind, Option<Rgb>),
    hollow: bool,
    t: f32,
    palette: &'static Palette,
) -> impl IntoElement {
    let (sx, sy) = reorder::SPREAD_SCALE;
    let look = sand::MarkLook {
        kind,
        color,
        hollow,
        level: 1.0 - t,
        stretch: (1.0 + (sx - 1.0) * t, 1.0 + (sy - 1.0) * t),
    };
    canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| sand::paint_kind_mark(bounds, 1.0, look, palette, window, cx),
    )
    .size(px(sand::MARK_SLOT))
    .flex_none()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn the_wave_travels_then_settles() {
        let mut s = ChoiceState::new(1, 3);
        let start = Instant::now();
        s.from = Some((0.0, 60.0));
        s.rects[0] = Some(Bounds {
            origin: gpui::point(px(0.0), px(0.0)),
            size: gpui::size(px(60.0), px(24.0)),
        });
        s.rects[1] = Some(Bounds {
            origin: gpui::point(px(60.0), px(0.0)),
            size: gpui::size(px(70.0), px(24.0)),
        });
        s.crossed = 1;
        s.start = Some(start);
        let mid = band_at(&s, start + Duration::from_millis(90));
        assert!(mid.is_some_and(|(_, _, travelling)| travelling));
        let settling = band_at(
            &s,
            start + motion::wave::TABS.duration(1) + Duration::from_millis(20),
        );
        assert!(settling.is_some_and(|(_, k, travelling)| !travelling && k > 0.0 && k < 1.0));
        let done = band_at(
            &s,
            start + motion::wave::TABS.duration(1) + motion::wave::TABS.settle,
        );
        assert!(done.is_none());
    }

    #[test]
    fn panel_tabs_use_the_structure_face() {
        let tabs = Segmented::new("tabs", ["a", "b"], 0).panel_tabs();
        assert_eq!(tabs.font, Role::Structure);
        let choice = Segmented::new("choice", ["a", "b"], 0);
        assert_eq!(choice.font, Role::Ui);
    }

    #[test]
    fn the_pill_in_the_hand_follows_a_little_behind_and_never_past() {
        // The pointer jumps 100px ahead of the copy and stays.
        let (mut lag, mut speed) = (-100.0_f32, 0.0_f32);
        let mut steps = 0;
        while lag.abs() > 0.25 {
            (lag, speed) = DraggedPill::follow(lag, speed, 1.0 / 60.0);
            assert!(lag <= 0.0, "overshot the pointer: {lag}");
            steps += 1;
            assert!(steps < 120, "still {lag}px behind after 2s");
        }
        // Behind for a while, not one frame (it has weight)...
        assert!(steps > 15, "{steps} frames");
        // ...and caught up well within a second.
        assert!(steps < 60, "{steps} frames");
    }

    #[test]
    fn reveal_x_shifts_edge_adjacent_tab_to_expose_overflowed_neighbors() {
        // Strip [0, 220], max_scroll 200 (content width 420).
        // Tab fully visible near the right edge [160, 218] while more tabs lie
        // off-screen to the right: shifts left so overflowed neighbors peek in.
        let next = reveal_x_offset(0.0, 220.0, 160.0, 218.0, 0.0, 200.0)
            .expect("right-edge tab should scroll left to expose overflow");
        assert!(
            next < -40.0,
            "expected meaningful leftward shift, got {next}"
        );

        // Once scrolled right (current_x = -120), clicking a tab near the left
        // edge [2, 58] shifts right to expose overflowed tabs to its left.
        let back = reveal_x_offset(0.0, 220.0, 2.0, 58.0, -120.0, 200.0)
            .expect("left-edge tab should scroll right to expose overflow");
        assert!(
            back > -80.0,
            "expected meaningful rightward shift, got {back}"
        );

        // Selecting a tab comfortably in the middle [80, 130] does not move.
        assert_eq!(reveal_x_offset(0.0, 220.0, 80.0, 130.0, -80.0, 200.0), None);

        // At the very end of the strip (current_x = -200), a right-edge tab
        // has no overflow to reveal and does not move further.
        assert_eq!(
            reveal_x_offset(0.0, 220.0, 160.0, 218.0, -200.0, 200.0),
            None
        );
    }

    #[test]
    fn segmented_band_shifts_origin_with_scroll_offset() {
        let mut s = ChoiceState::new(1, 3);
        let start = Instant::now();
        s.from = Some((20.0, 60.0));
        s.from_scroll_x = 0.0;
        s.cur_scroll_x = 0.0;
        s.rects[1] = Some(Bounds {
            origin: gpui::point(px(80.0), px(0.0)),
            size: gpui::size(px(60.0), px(24.0)),
        });
        s.crossed = 1;
        s.start = Some(start);

        let (at_start_unscrolled, _, _) = band_at(&s, start).expect("band at t=0");

        s.cur_scroll_x = -40.0;
        s.rects[1] = Some(Bounds {
            origin: gpui::point(px(40.0), px(0.0)),
            size: gpui::size(px(60.0), px(24.0)),
        });
        let (at_start_scrolled, _, _) = band_at(&s, start).expect("band at t=0 scrolled");
        assert!(
            ((at_start_scrolled.1 - at_start_unscrolled.1) - (-40.0)).abs() < 1e-3,
            "expected wave start to track -40px scroll delta: {at_start_unscrolled:?} -> {at_start_scrolled:?}"
        );
    }
}
