//! Smooth horizontal scroll reveal for [`Segmented::reveal_in`] under GPUI's
//! test platform: selecting an edge-adjacent or off-screen tab glides smoothly
//! across frames, snaps under `reduce_motion` and on initial mount, and yields
//! immediately to external offset changes or manual wheel scrolling.

use std::time::{Duration, Instant};

use dr_ui::{
    anim,
    components::{Segmented, choice::REVEAL_PEEK, scroll_x},
    style::child_id,
    theme::set_reduce_motion,
    tokens::motion,
};
use gpui::{
    Context, ElementId, InteractiveElement as _, IntoElement, Modifiers, ParentElement as _,
    Render, ScrollDelta, ScrollEvent, ScrollHandle, ScrollSource, StatefulInteractiveElement as _,
    Styled as _, TestAppContext, TouchPhase, VisualTestContext, Window, div, point, px,
};

const STRIP_WIDTH: f32 = 280.0;
const TAB_COUNT: usize = 10;

struct FreezeGuard;

impl FreezeGuard {
    fn at(t: Instant) -> Self {
        anim::freeze(Some(t));
        Self
    }

    fn set(&self, t: Instant) {
        anim::freeze(Some(t));
    }
}

impl Drop for FreezeGuard {
    fn drop(&mut self) {
        anim::freeze(None);
    }
}

struct StripHost {
    labels: Vec<String>,
    selected: usize,
    scroll: ScrollHandle,
}

impl Render for StripHost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().p(px(20.0)).child(
            scroll_x("strip", cx)
                .debug_selector(|| "strip".into())
                .w(px(STRIP_WIDTH))
                .flex()
                .flex_row()
                .items_center()
                .track_scroll(&self.scroll)
                .child(
                    Segmented::new("tabs", self.labels.clone(), self.selected)
                        .panel_tabs()
                        .pad_x(14.0)
                        .reveal_in(self.scroll.clone()),
                ),
        )
    }
}

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

fn mount(
    cx: &mut TestAppContext,
    selected: usize,
) -> (
    gpui::Entity<StripHost>,
    ScrollHandle,
    &mut VisualTestContext,
) {
    let scroll = ScrollHandle::new();
    let handle = scroll.clone();
    let (view, cx) = cx.add_window_view(move |_, _| StripHost {
        labels: (0..TAB_COUNT).map(|i| format!("Tab {i:02}")).collect(),
        selected,
        scroll: handle,
    });
    frame(cx);
    frame(cx);
    (view, scroll, cx)
}

fn select(view: &gpui::Entity<StripHost>, cx: &mut VisualTestContext, index: usize) {
    view.update(cx, |h, cx| {
        h.selected = index;
        cx.notify();
    });
    frame(cx);
}

fn offset_x(scroll: &ScrollHandle) -> f32 {
    f32::from(scroll.offset().x)
}

#[gpui::test]
fn initial_mount_snaps_without_fly_in_and_selection_glides_smoothly(cx: &mut TestAppContext) {
    let t0 = Instant::now();
    let clock = FreezeGuard::at(t0);

    let (_initial_view, initial_scroll, _initial_cx) = mount(cx, TAB_COUNT - 1);
    assert!(
        f32::from(initial_scroll.max_offset().x) > 100.0,
        "tabs must overflow the {STRIP_WIDTH}px strip"
    );
    assert!(
        offset_x(&initial_scroll) < -100.0,
        "initial mount should snap off-screen tab into view, got {}",
        offset_x(&initial_scroll)
    );

    let (view, scroll, vcx) = mount(cx, 0);
    assert!(
        offset_x(&scroll).abs() < 0.5,
        "initial offset at tab 0 should be 0, got {}",
        offset_x(&scroll)
    );

    let target_tab = 4;
    let duration = motion::wave::fast_duration(target_tab as u32);
    select(&view, vcx, target_tab);
    assert!(
        offset_x(&scroll).abs() < 0.5,
        "smooth scroll should not snap on the selection frame, got {}",
        offset_x(&scroll)
    );

    clock.set(t0 + duration / 2);
    frame(vcx);
    let mid_x = offset_x(&scroll);

    clock.set(t0 + duration);
    frame(vcx);
    let end_x = offset_x(&scroll);
    assert!(
        end_x < -40.0,
        "expected meaningful leftward scroll, got {end_x}"
    );
    assert!(
        mid_x < -5.0 && mid_x > end_x + 5.0,
        "expected mid-flight offset strictly between 0 and {end_x}, got {mid_x}"
    );

    clock.set(t0 + duration + Duration::from_millis(100));
    frame(vcx);
    assert!(
        (offset_x(&scroll) - end_x).abs() < 0.5,
        "offset should stay settled after animation completes"
    );

    vcx.update(|_, cx| set_reduce_motion(Some(true), cx));
    select(&view, vcx, 0);
    assert!(
        offset_x(&scroll).abs() < 0.5,
        "reduce_motion should snap immediately to 0, got {}",
        offset_x(&scroll)
    );
    vcx.update(|_, cx| set_reduce_motion(None, cx));
}

#[gpui::test]
fn reduce_motion_enabled_mid_flight_snaps_to_target(cx: &mut TestAppContext) {
    let t0 = Instant::now();
    let clock = FreezeGuard::at(t0);
    let (view, scroll, vcx) = mount(cx, 0);

    let target_tab = 5;
    let duration = motion::wave::fast_duration(target_tab as u32);
    select(&view, vcx, target_tab);

    clock.set(t0 + duration / 4);
    frame(vcx);
    let early_x = offset_x(&scroll);
    assert!(early_x < -5.0, "expected animation in progress: {early_x}");

    vcx.update(|_, cx| set_reduce_motion(Some(true), cx));
    frame(vcx);
    let snapped_x = offset_x(&scroll);
    assert!(
        snapped_x < early_x - 10.0,
        "expected immediate snap from {early_x} toward target, got {snapped_x}"
    );

    clock.set(t0 + duration * 2);
    frame(vcx);
    assert!(
        (offset_x(&scroll) - snapped_x).abs() < 0.5,
        "expected offset to remain at snapped target {snapped_x}, got {}",
        offset_x(&scroll)
    );
    vcx.update(|_, cx| set_reduce_motion(None, cx));
}

#[gpui::test]
fn external_offset_change_cancels_active_scroll_animation(cx: &mut TestAppContext) {
    let t0 = Instant::now();
    let clock = FreezeGuard::at(t0);
    let (view, scroll, vcx) = mount(cx, 0);

    let target_tab = 6;
    let duration = motion::wave::fast_duration(target_tab as u32);
    select(&view, vcx, target_tab);

    clock.set(t0 + duration / 3);
    frame(vcx);
    let mid_x = offset_x(&scroll);
    assert!(mid_x < -5.0, "animation should be in flight, got {mid_x}");

    let manual_x = -2.0;
    scroll.set_offset(point(px(manual_x), px(0.0)));

    clock.set(t0 + duration / 2);
    frame(vcx);
    assert!(
        (offset_x(&scroll) - manual_x).abs() < 0.5,
        "external offset change must cancel animation without snapping back: expected {manual_x}, got {}",
        offset_x(&scroll)
    );

    clock.set(t0 + duration * 2);
    frame(vcx);
    assert!(
        (offset_x(&scroll) - manual_x).abs() < 0.5,
        "cancelled animation must stay cancelled after duration: expected {manual_x}, got {}",
        offset_x(&scroll)
    );
}

#[gpui::test]
fn manual_wheel_scroll_cancels_animation_and_still_scrolls_parent(cx: &mut TestAppContext) {
    let t0 = Instant::now();
    let clock = FreezeGuard::at(t0);
    let (view, scroll, vcx) = mount(cx, 0);

    let strip = vcx.debug_bounds("strip").expect("strip bounds");
    let over_tabs = strip.center();
    let target_tab = 6;
    let duration = motion::wave::fast_duration(target_tab as u32);

    select(&view, vcx, target_tab);
    assert!(offset_x(&scroll).abs() < 0.5);
    vcx.simulate_event(ScrollEvent {
        position: over_tabs,
        delta: ScrollDelta::Pixels(point(px(40.0), px(0.0))),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    });
    clock.set(t0 + duration / 2);
    frame(vcx);
    assert!(
        offset_x(&scroll).abs() < 0.5,
        "manual wheel tick at strip edge must cancel scroll animation, got {}",
        offset_x(&scroll)
    );
    clock.set(t0 + duration * 2);
    frame(vcx);
    assert!(
        offset_x(&scroll).abs() < 0.5,
        "scroll animation must remain cancelled at edge, got {}",
        offset_x(&scroll)
    );

    let t1 = t0 + duration * 3;
    clock.set(t1);
    select(&view, vcx, 0);
    frame(vcx);

    let t2 = t1 + Duration::from_millis(50);
    clock.set(t2);
    select(&view, vcx, target_tab);
    clock.set(t2 + duration / 3);
    frame(vcx);
    let mid_x = offset_x(&scroll);
    assert!(mid_x < -10.0, "expected mid-flight scroll, got {mid_x}");

    vcx.simulate_event(ScrollEvent {
        position: over_tabs,
        delta: ScrollDelta::Pixels(point(px(12.0), px(0.0))),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    });
    frame(vcx);
    let after_wheel = offset_x(&scroll);
    assert!(
        after_wheel > mid_x + 5.0,
        "passive on_scroll must let wheel event reach parent scroll_x: before={mid_x}, after={after_wheel}"
    );

    clock.set(t2 + duration * 2);
    frame(vcx);
    assert!(
        (offset_x(&scroll) - after_wheel).abs() < 0.5,
        "animation must stay cancelled after manual scroll: expected {after_wheel}, got {}",
        offset_x(&scroll)
    );
}

#[gpui::test]
fn selecting_already_visible_tab_cancels_in_flight_scroll(cx: &mut TestAppContext) {
    let t0 = Instant::now();
    let clock = FreezeGuard::at(t0);
    let (view, scroll, vcx) = mount(cx, 0);

    let duration = motion::wave::fast_duration((TAB_COUNT - 1) as u32);
    select(&view, vcx, TAB_COUNT - 1);
    clock.set(t0 + duration / 5);
    frame(vcx);
    let early_x = offset_x(&scroll);
    assert!(early_x < -10.0, "expected leftward motion, got {early_x}");

    let strip = vcx.debug_bounds("strip").expect("strip bounds");
    let group_id = ElementId::from("tabs");
    let centered = (0..TAB_COUNT)
        .find(|&i| {
            let sel: &'static str = Box::leak(
                child_id(&group_id, format!("Tab {i:02}"))
                    .to_string()
                    .into_boxed_str(),
            );
            vcx.debug_bounds(sel).is_some_and(|b| {
                f32::from(b.left() - strip.left()) > REVEAL_PEEK + 1.0
                    && f32::from(strip.right() - b.right()) > REVEAL_PEEK + 1.0
            })
        })
        .expect("a tab should sit comfortably in the middle of the strip");

    clock.set(t0 + duration / 5 + Duration::from_millis(20));
    select(&view, vcx, centered);
    assert!(
        (offset_x(&scroll) - early_x).abs() < 0.5,
        "selecting a centered tab mid-flight should not step the old scroll: expected {early_x}, got {}",
        offset_x(&scroll)
    );

    clock.set(t0 + duration * 2);
    frame(vcx);
    assert!(
        (offset_x(&scroll) - early_x).abs() < 0.5,
        "selecting an already-visible tab should cancel prior scroll: expected {early_x}, got {}",
        offset_x(&scroll)
    );
}

/// A wheel that only turns up and down moves a strip sideways; a finger
/// that goes up and down over one does not (the author, 2026-12-26).
#[gpui::test]
fn a_finger_going_up_leaves_a_strip_where_it_is(cx: &mut TestAppContext) {
    let (_view, scroll, cx) = mount(cx, 0);
    let pan = |cx: &mut VisualTestContext, by: (f32, f32)| {
        let before = offset_x(&scroll);
        for (touch_phase, by) in [
            (TouchPhase::Started, (0.0, 0.0)),
            (TouchPhase::Moved, by),
            (TouchPhase::Ended, (0.0, 0.0)),
        ] {
            cx.simulate_event(ScrollEvent {
                position: point(px(80.0), px(30.0)),
                delta: ScrollDelta::Pixels(point(px(by.0), px(by.1))),
                touch_phase,
                ..Default::default()
            });
        }
        frame(cx);
        offset_x(&scroll) - before
    };
    assert_eq!(pan(cx, (0.0, -40.0)), -40.0);
    cx.update(|_, cx| dr_ui::touch::set_phone(true, cx));
    frame(cx);
    assert_eq!(pan(cx, (0.0, -40.0)), 0.0);
    assert_eq!(pan(cx, (-3.0, -40.0)), 0.0);
    assert_eq!(pan(cx, (-40.0, -3.0)), -40.0);
}
