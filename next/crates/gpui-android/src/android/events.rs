//! Conversion from Android input events to GPUI input events.
//!
//! The functions take plain numbers and enums, so they run without the NDK or
//! JNI. `application` reads each `MotionEvent` and `KeyEvent` into [`Motion`]
//! and [`Key`].
//!
//! A touch sends one [`TouchEvent`] per pointer sample, as the iOS platform
//! does. GPUI builds taps, scrolls and long presses from those events.

use super::keymap::{self, AKEY_EVENT_ACTION_DOWN, AKEY_EVENT_ACTION_UP};
use crate::pinch::{Change, Finger};
use gpui::{
    DispatchEventResult, Instant, KeyDownEvent, KeyUpEvent, Modifiers, PlatformInput, Point,
    TouchEvent, TouchId, TouchPhase, px,
};
use std::time::Duration;

/// The kind of an Android `MotionEvent`, as touch input uses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MotionKind {
    Down,
    PointerDown,
    Move,
    PointerUp,
    Up,
    Cancel,
    /// Hover and scroll events, which touch input ignores.
    Other,
}

/// One pointer of a `MotionEvent`, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pointer {
    pub(super) id: i32,
    pub(super) x: f32,
    pub(super) y: f32,
}

/// A `MotionEvent` with the fields that touch input reads.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Motion {
    pub(super) kind: MotionKind,
    /// The pointer a pointer-down or pointer-up is about, as an index into
    /// `pointers`.
    pub(super) action_index: usize,
    /// Every pointer of the event, in index order.
    pub(super) pointers: Vec<Pointer>,
    /// When the event was sampled, in nanoseconds on `CLOCK_MONOTONIC`.
    pub(super) event_time_ns: i64,
}

impl Motion {
    /// Drifting: what the event says to `crate::pinch`. `None` for one that is no
    /// touch.
    pub(super) fn pinch_change(&self) -> Option<Change> {
        Some(match self.kind {
            MotionKind::Down | MotionKind::PointerDown => Change::Down,
            MotionKind::Move => Change::Moved,
            MotionKind::PointerUp | MotionKind::Up => {
                Change::Up(self.pointers.get(self.action_index)?.id)
            }
            MotionKind::Cancel => Change::Cancelled,
            MotionKind::Other => return None,
        })
    }

    /// Drifting: every finger down, in logical pixels.
    pub(super) fn fingers(&self, scale: f32) -> Vec<Finger> {
        self.pointers
            .iter()
            .map(|p| (p.id, Point::new(px(p.x / scale), px(p.y / scale))))
            .collect()
    }
}

/// A `KeyEvent` with the fields that key input reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Key {
    /// A `KEYCODE_*` value.
    pub(super) key_code: i32,
    /// An `AKEY_EVENT_ACTION_*` value.
    pub(super) action: i32,
    pub(super) meta_state: i32,
    pub(super) repeat_count: i32,
    /// The character the key produces with `meta_state`, or 0.
    pub(super) unicode_char: u32,
}

/// One moment on the event clock and on [`Instant`].
#[derive(Clone, Copy, Debug)]
pub(super) struct Clock {
    pub(super) monotonic_ns: i64,
    pub(super) instant: Instant,
}

impl Clock {
    /// The current moment on both clocks.
    pub(super) fn now() -> Self {
        Self {
            monotonic_ns: monotonic_ns(),
            instant: Instant::now(),
        }
    }

    /// The [`Instant`] of a sample taken at `event_time_ns`, found from the
    /// sample's age on the event clock. `None` if the age does not fit in an
    /// [`Instant`].
    fn sampled_at(&self, event_time_ns: i64) -> Option<Instant> {
        let age = self.monotonic_ns.saturating_sub(event_time_ns).max(0);
        self.instant.checked_sub(Duration::from_nanos(age as u64))
    }
}

/// `CLOCK_MONOTONIC` in nanoseconds, the clock that event times are read on.
/// Zero if the clock cannot be read, so every sample then has no age.
fn monotonic_ns() -> i64 {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `time` is a valid, writable timespec.
    if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut time) } != 0 {
        return 0;
    }
    let elapsed = Duration::new(
        u64::try_from(time.tv_sec).unwrap_or(0),
        u32::try_from(time.tv_nsec).unwrap_or(0),
    );
    i64::try_from(elapsed.as_nanos()).unwrap_or(0)
}

/// Turns pointer samples into [`TouchEvent`]s.
///
/// Android reuses pointer ids from one touch to the next, but GPUI needs a
/// [`TouchId`] that no later touch reuses. This keeps the GPUI id of each
/// touch in progress.
#[derive(Debug, Default)]
pub(super) struct Touches {
    last_id: u64,
    /// The pointer ids of the touches in progress, with their GPUI ids.
    active: Vec<(i32, TouchId)>,
}

impl Touches {
    /// The touch events of one `MotionEvent`, in pointer order. `scale` is the
    /// number of physical pixels per logical pixel.
    ///
    /// A pointer-down or pointer-up event changes one pointer, so only that
    /// pointer sends an event. A pointer without a touch in progress is dropped.
    pub(super) fn motion_events(
        &mut self,
        motion: &Motion,
        scale: f32,
        clock: &Clock,
    ) -> Vec<TouchEvent> {
        let phase = match motion.kind {
            MotionKind::Down | MotionKind::PointerDown => TouchPhase::Started,
            MotionKind::Move => TouchPhase::Moved,
            MotionKind::PointerUp | MotionKind::Up => TouchPhase::Ended,
            MotionKind::Cancel => TouchPhase::Cancelled,
            MotionKind::Other => return Vec::new(),
        };
        let only_action_pointer =
            matches!(motion.kind, MotionKind::PointerDown | MotionKind::PointerUp);
        let timestamp = clock.sampled_at(motion.event_time_ns);
        let mut events = Vec::with_capacity(motion.pointers.len());
        for (index, pointer) in motion.pointers.iter().enumerate() {
            if only_action_pointer && index != motion.action_index {
                continue;
            }
            if let Some(event) = self.touch(*pointer, phase, scale, timestamp) {
                events.push(event);
            }
        }
        events
    }

    /// Drifting: ends every touch in progress where its finger is. What the
    /// fingers do until they lift is dropped, as for any pointer without one.
    pub(super) fn cancel(&mut self, motion: &Motion, scale: f32) -> Vec<TouchEvent> {
        motion
            .pointers
            .iter()
            .filter_map(|pointer| self.touch(*pointer, TouchPhase::Cancelled, scale, None))
            .collect()
    }

    fn touch(
        &mut self,
        pointer: Pointer,
        phase: TouchPhase,
        scale: f32,
        timestamp: Option<Instant>,
    ) -> Option<TouchEvent> {
        let id = match phase {
            TouchPhase::Started => {
                self.last_id += 1;
                let id = TouchId(self.last_id);
                self.active
                    .retain(|(pointer_id, _)| *pointer_id != pointer.id);
                self.active.push((pointer.id, id));
                id
            }
            TouchPhase::Moved | TouchPhase::Ended | TouchPhase::Cancelled => {
                let index = self
                    .active
                    .iter()
                    .position(|(pointer_id, _)| *pointer_id == pointer.id)?;
                let id = self.active[index].1;
                if phase != TouchPhase::Moved {
                    self.active.swap_remove(index);
                }
                id
            }
        };
        Some(TouchEvent {
            id,
            phase,
            position: Point::new(px(pointer.x / scale), px(pointer.y / scale)),
            predicted_position: None,
            force: None,
            timestamp,
        })
    }
}

/// Whether a key is a volume key. Volume keys always go to the system.
pub(super) fn is_system_key(key_code: i32) -> bool {
    matches!(
        key_code,
        keymap::AKEYCODE_VOLUME_UP | keymap::AKEYCODE_VOLUME_DOWN | keymap::AKEYCODE_VOLUME_MUTE
    )
}

/// The key-down or key-up input for `key`. `None` when the key has no GPUI key
/// or the action is neither down nor up.
pub(super) fn key_input(key: &Key) -> Option<PlatformInput> {
    let keystroke =
        keymap::android_key_to_keystroke(key.key_code, key.meta_state, key.unicode_char)?;
    match key.action {
        AKEY_EVENT_ACTION_DOWN => Some(PlatformInput::KeyDown(KeyDownEvent {
            keystroke,
            is_held: key.repeat_count > 0,
            prefer_character_input: false,
        })),
        AKEY_EVENT_ACTION_UP => Some(PlatformInput::KeyUp(KeyUpEvent { keystroke })),
        _ => None,
    }
}

/// Who took a key-down: GPUI, or the app's back action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Consumer {
    Gpui,
    BackAction,
}

/// The presses in progress and who took each one, by key code.
///
/// A key-up follows its key-down. A press that GPUI or the back action took is
/// answered by that consumer alone. A press that nobody took falls through to
/// the system as a whole.
#[derive(Debug, Default)]
pub(super) struct KeyPresses {
    taken: Vec<(i32, Consumer)>,
}

impl KeyPresses {
    /// Records a key-down and who took it. Returns whether the key falls
    /// through to the system.
    pub(super) fn press(&mut self, key_code: i32, consumer: Option<Consumer>) -> bool {
        self.taken.retain(|(code, _)| *code != key_code);
        match consumer {
            Some(consumer) => {
                self.taken.push((key_code, consumer));
                false
            }
            None => true,
        }
    }

    /// Who took the press in progress for `key_code`.
    pub(super) fn held_by(&self, key_code: i32) -> Option<Consumer> {
        self.taken
            .iter()
            .find(|(code, _)| *code == key_code)
            .map(|(_, consumer)| *consumer)
    }

    /// Records a key-up. Returns who took the matching key-down, if anyone did.
    pub(super) fn release(&mut self, key_code: i32) -> Option<Consumer> {
        let index = self.taken.iter().position(|(code, _)| *code == key_code)?;
        Some(self.taken.swap_remove(index).1)
    }
}

/// What the system Back key does with one key event. Back never reaches GPUI
/// as a key: the app's back action takes the press, or the system keeps it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BackStep {
    /// The back action takes the key-down. Its key-up runs the action.
    Take,
    /// The key-up of a press that the back action took: the action runs.
    Run,
    /// The system handles the key event.
    System,
}

/// The step for one event of the Back key. `available` is whether the app's
/// back action is enabled and has a handler. `held_by` is who took the press
/// in progress, if anyone did.
///
/// A first down (repeat count 0) starts a press, so only `available` decides
/// it. The repeats of a press the action took stay with the action. The
/// key-up of such a press runs the action. Everything else goes to the system.
pub(super) fn back_step(
    action: i32,
    repeat_count: i32,
    available: bool,
    held_by: Option<Consumer>,
) -> BackStep {
    match action {
        AKEY_EVENT_ACTION_DOWN if repeat_count == 0 && available => BackStep::Take,
        AKEY_EVENT_ACTION_DOWN if repeat_count > 0 && held_by == Some(Consumer::BackAction) => {
            BackStep::Take
        }
        AKEY_EVENT_ACTION_UP if held_by == Some(Consumer::BackAction) => BackStep::Run,
        _ => BackStep::System,
    }
}

/// Whether GPUI handled an input, from what its dispatch returned: a handler
/// stopped the input or prevented its default. An input with no result, because
/// no callback is set, is not handled.
pub(super) fn is_handled(result: Option<DispatchEventResult>) -> bool {
    result.is_some_and(|result| !result.propagate || result.default_prevented)
}

/// The text that a key press types into the focused field, when the app did not
/// take the press. `result` is what the app's input callback returned, and no
/// result counts as letting the press through. The press types its character
/// only when it got through, a field can take text, and the press has no
/// modifier but Shift. A Ctrl or Alt chord types nothing.
pub(super) fn typed_text<'a>(
    input: &'a PlatformInput,
    result: Option<&DispatchEventResult>,
    has_input_handler: bool,
) -> Option<&'a str> {
    let PlatformInput::KeyDown(event) = input else {
        return None;
    };
    let propagated = result.is_none_or(|result| result.propagate);
    if !propagated || !has_input_handler {
        return None;
    }
    if !event.keystroke.modifiers.is_subset_of(&Modifiers::shift()) {
        return None;
    }
    event.keystroke.key_char.as_deref()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::Keystroke;

    const SCALE: f32 = 2.;

    fn clock() -> Clock {
        Clock {
            monotonic_ns: 1_000_000_000,
            instant: Instant::now(),
        }
    }

    fn pointer(id: i32, x: f32, y: f32) -> Pointer {
        Pointer { id, x, y }
    }

    fn motion(kind: MotionKind, action_index: usize, pointers: &[Pointer]) -> Motion {
        Motion {
            kind,
            action_index,
            pointers: pointers.to_vec(),
            event_time_ns: 1_000_000_000,
        }
    }

    fn send(touches: &mut Touches, motion: Motion) -> Vec<TouchEvent> {
        touches.motion_events(&motion, SCALE, &clock())
    }

    fn phases(events: &[TouchEvent]) -> Vec<(u64, TouchPhase)> {
        events
            .iter()
            .map(|event| (event.id.0, event.phase))
            .collect()
    }

    #[test]
    fn tap_is_started_then_ended_at_the_logical_position() {
        let mut touches = Touches::default();
        let down = send(
            &mut touches,
            motion(MotionKind::Down, 0, &[pointer(0, 100., 200.)]),
        );
        let up = send(
            &mut touches,
            motion(MotionKind::Up, 0, &[pointer(0, 100., 200.)]),
        );

        assert_eq!(down.len(), 1);
        assert_eq!(down[0].phase, TouchPhase::Started);
        assert_eq!(down[0].position, Point::new(px(50.), px(100.)));
        assert_eq!(down[0].predicted_position, None);
        assert_eq!(down[0].force, None);
        assert_eq!(up.len(), 1);
        assert_eq!(up[0].phase, TouchPhase::Ended);
        assert_eq!(up[0].id, down[0].id);
        assert_eq!(up[0].position, down[0].position);
    }

    #[test]
    fn drag_sends_a_moved_sample_for_each_move() {
        let mut touches = Touches::default();
        send(
            &mut touches,
            motion(MotionKind::Down, 0, &[pointer(0, 10., 10.)]),
        );
        let moved = send(
            &mut touches,
            motion(MotionKind::Move, 0, &[pointer(0, 20., 30.)]),
        );
        let again = send(
            &mut touches,
            motion(MotionKind::Move, 0, &[pointer(0, 24., 40.)]),
        );

        assert_eq!(phases(&moved), [(1, TouchPhase::Moved)]);
        assert_eq!(moved[0].position, Point::new(px(10.), px(15.)));
        assert_eq!(phases(&again), [(1, TouchPhase::Moved)]);
        assert_eq!(again[0].position, Point::new(px(12.), px(20.)));
    }

    #[test]
    fn pointer_down_and_up_change_only_their_own_pointer() {
        let mut touches = Touches::default();
        let first = send(
            &mut touches,
            motion(MotionKind::Down, 0, &[pointer(0, 0., 0.)]),
        );
        let second = send(
            &mut touches,
            motion(
                MotionKind::PointerDown,
                1,
                &[pointer(0, 0., 0.), pointer(1, 8., 8.)],
            ),
        );
        assert_eq!(second.len(), 1, "only the new pointer starts");
        assert_eq!(second[0].phase, TouchPhase::Started);
        assert_ne!(second[0].id, first[0].id);

        let both = [pointer(0, 2., 2.), pointer(1, 10., 10.)];
        let moves = send(&mut touches, motion(MotionKind::Move, 0, &both));
        assert_eq!(
            phases(&moves),
            [
                (first[0].id.0, TouchPhase::Moved),
                (second[0].id.0, TouchPhase::Moved),
            ]
        );

        let lifted = send(&mut touches, motion(MotionKind::PointerUp, 0, &both));
        assert_eq!(phases(&lifted), [(first[0].id.0, TouchPhase::Ended)]);

        let last = send(
            &mut touches,
            motion(MotionKind::Up, 0, &[pointer(1, 10., 10.)]),
        );
        assert_eq!(phases(&last), [(second[0].id.0, TouchPhase::Ended)]);
    }

    #[test]
    fn cancel_ends_every_touch_in_progress() {
        let mut touches = Touches::default();
        send(
            &mut touches,
            motion(MotionKind::Down, 0, &[pointer(0, 0., 0.)]),
        );
        let second = send(
            &mut touches,
            motion(
                MotionKind::PointerDown,
                1,
                &[pointer(0, 0., 0.), pointer(1, 4., 4.)],
            ),
        );
        let cancelled = send(
            &mut touches,
            motion(
                MotionKind::Cancel,
                0,
                &[pointer(0, 0., 0.), pointer(1, 4., 4.)],
            ),
        );
        assert_eq!(
            phases(&cancelled),
            [
                (1, TouchPhase::Cancelled),
                (second[0].id.0, TouchPhase::Cancelled)
            ]
        );

        let after = send(
            &mut touches,
            motion(MotionKind::Move, 0, &[pointer(0, 1., 1.)]),
        );
        assert!(after.is_empty(), "a cancelled pointer sends nothing more");
    }

    #[test]
    fn a_reused_pointer_id_gets_a_new_touch_id() {
        let mut touches = Touches::default();
        let first = send(
            &mut touches,
            motion(MotionKind::Down, 0, &[pointer(0, 0., 0.)]),
        );
        send(
            &mut touches,
            motion(MotionKind::Up, 0, &[pointer(0, 0., 0.)]),
        );
        let second = send(
            &mut touches,
            motion(MotionKind::Down, 0, &[pointer(0, 0., 0.)]),
        );
        assert_ne!(first[0].id, second[0].id);
    }

    #[test]
    fn move_of_an_unknown_pointer_is_dropped() {
        let mut touches = Touches::default();
        let events = send(
            &mut touches,
            motion(MotionKind::Move, 0, &[pointer(9, 1., 1.)]),
        );
        assert!(events.is_empty());
        let up = send(
            &mut touches,
            motion(MotionKind::Up, 0, &[pointer(9, 1., 1.)]),
        );
        assert!(up.is_empty());
    }

    #[test]
    fn hover_events_send_nothing() {
        let mut touches = Touches::default();
        let events = send(
            &mut touches,
            motion(MotionKind::Other, 0, &[pointer(0, 1., 1.)]),
        );
        assert!(events.is_empty());
    }

    #[test]
    fn positions_scale_from_physical_to_logical_pixels() {
        // 2.625 is 21/8, so these physical positions map to exact logical ones.
        let mut touches = Touches::default();
        let events = touches.motion_events(
            &motion(MotionKind::Down, 0, &[pointer(0, 262.5, 525.)]),
            2.625,
            &clock(),
        );
        assert_eq!(events[0].position, Point::new(px(100.), px(200.)));
    }

    #[test]
    fn sample_time_is_its_age_on_the_event_clock() {
        let clock = clock();
        let mut touches = Touches::default();
        let sampled = Motion {
            event_time_ns: clock.monotonic_ns - 5_000_000,
            ..motion(MotionKind::Down, 0, &[pointer(0, 0., 0.)])
        };
        let events = touches.motion_events(&sampled, SCALE, &clock);
        assert_eq!(
            events[0].timestamp,
            clock.instant.checked_sub(Duration::from_millis(5))
        );
    }

    #[test]
    fn sample_time_after_now_is_now() {
        let clock = clock();
        let future = Motion {
            event_time_ns: clock.monotonic_ns + 5_000_000,
            ..motion(MotionKind::Down, 0, &[pointer(0, 0., 0.)])
        };
        let events = Touches::default().motion_events(&future, SCALE, &clock);
        assert_eq!(events[0].timestamp, Some(clock.instant));
    }

    fn key(key_code: i32, action: i32, repeat_count: i32, unicode_char: u32) -> Key {
        Key {
            key_code,
            action,
            meta_state: 0,
            repeat_count,
            unicode_char,
        }
    }

    #[test]
    fn key_down_sends_key_down_with_its_keystroke() {
        let input = key_input(&key(
            keymap::AKEYCODE_A,
            AKEY_EVENT_ACTION_DOWN,
            0,
            'a' as u32,
        ));
        let Some(PlatformInput::KeyDown(event)) = input else {
            panic!("expected a key down, got {input:?}");
        };
        assert_eq!(event.keystroke.key, "a");
        assert_eq!(event.keystroke.key_char.as_deref(), Some("a"));
        assert!(!event.is_held);
        assert!(!event.prefer_character_input);
    }

    #[test]
    fn repeated_key_down_is_held() {
        let input = key_input(&key(
            keymap::AKEYCODE_A,
            AKEY_EVENT_ACTION_DOWN,
            2,
            'a' as u32,
        ));
        let Some(PlatformInput::KeyDown(event)) = input else {
            panic!("expected a key down, got {input:?}");
        };
        assert!(event.is_held);
    }

    #[test]
    fn key_up_sends_key_up() {
        let input = key_input(&key(
            keymap::AKEYCODE_A,
            AKEY_EVENT_ACTION_UP,
            0,
            'a' as u32,
        ));
        let Some(PlatformInput::KeyUp(event)) = input else {
            panic!("expected a key up, got {input:?}");
        };
        assert_eq!(event.keystroke.key, "a");
    }

    #[test]
    fn shifted_letter_keeps_the_character_it_produced() {
        let mut shifted = key(keymap::AKEYCODE_A, AKEY_EVENT_ACTION_DOWN, 0, 'A' as u32);
        shifted.meta_state = keymap::AMETA_SHIFT_ON;
        let Some(PlatformInput::KeyDown(event)) = key_input(&shifted) else {
            panic!("expected a key down");
        };
        assert_eq!(event.keystroke.key, "a");
        assert_eq!(event.keystroke.key_char.as_deref(), Some("A"));
        assert!(event.keystroke.modifiers.shift);
    }

    #[test]
    fn keys_without_a_gpui_key_send_nothing() {
        assert!(
            key_input(&key(
                keymap::AKEYCODE_SHIFT_LEFT,
                AKEY_EVENT_ACTION_DOWN,
                0,
                0
            ))
            .is_none()
        );
        assert!(key_input(&key(99_999, AKEY_EVENT_ACTION_DOWN, 0, 0)).is_none());
        assert!(key_input(&key(keymap::AKEYCODE_A, 2, 0, 'a' as u32)).is_none());
    }

    #[test]
    fn volume_keys_are_system_keys() {
        assert!(is_system_key(keymap::AKEYCODE_VOLUME_UP));
        assert!(is_system_key(keymap::AKEYCODE_VOLUME_DOWN));
        assert!(is_system_key(keymap::AKEYCODE_VOLUME_MUTE));
        assert!(!is_system_key(keymap::AKEYCODE_BACK));
        assert!(!is_system_key(keymap::AKEYCODE_A));
    }

    #[test]
    fn back_is_taken_by_the_back_action_when_it_is_available() {
        let back = keymap::AKEYCODE_BACK;
        assert_eq!(
            back_step(AKEY_EVENT_ACTION_DOWN, 0, true, None),
            BackStep::Take
        );
        assert_eq!(
            back_step(AKEY_EVENT_ACTION_UP, 0, true, Some(Consumer::BackAction)),
            BackStep::Run
        );

        let mut presses = KeyPresses::default();
        assert!(!presses.press(back, Some(Consumer::BackAction)));
        assert_eq!(presses.release(back), Some(Consumer::BackAction));
    }

    #[test]
    fn back_goes_to_the_system_when_the_back_action_is_unavailable() {
        assert_eq!(
            back_step(AKEY_EVENT_ACTION_DOWN, 0, false, None),
            BackStep::System
        );
        assert_eq!(
            back_step(AKEY_EVENT_ACTION_UP, 0, false, None),
            BackStep::System
        );
        // A press that the action did not take is released to the system too.
        assert_eq!(
            back_step(AKEY_EVENT_ACTION_UP, 0, true, None),
            BackStep::System
        );
    }

    #[test]
    fn repeats_follow_the_press_they_repeat() {
        // Repeats of a taken press stay with the action, even if it became unavailable.
        assert_eq!(
            back_step(AKEY_EVENT_ACTION_DOWN, 3, false, Some(Consumer::BackAction)),
            BackStep::Take
        );
        // A repeat of a press that the system keeps is the system's.
        assert_eq!(
            back_step(AKEY_EVENT_ACTION_DOWN, 1, true, None),
            BackStep::System
        );
    }

    #[test]
    fn a_first_down_is_decided_by_availability_alone() {
        // A press record left by a key-up that never arrived must not
        // keep a new press with the action.
        assert_eq!(
            back_step(AKEY_EVENT_ACTION_DOWN, 0, false, Some(Consumer::BackAction)),
            BackStep::System
        );
    }

    #[test]
    fn keys_nobody_took_fall_through_and_taken_keys_stay() {
        let enter = keymap::AKEYCODE_ENTER;
        let mut presses = KeyPresses::default();

        assert!(presses.press(enter, None));
        assert_eq!(presses.release(enter), None);

        assert!(!presses.press(enter, Some(Consumer::Gpui)));
        assert_eq!(presses.release(enter), Some(Consumer::Gpui));
    }

    #[test]
    fn each_release_follows_its_own_press() {
        let mut presses = KeyPresses::default();
        assert!(!presses.press(keymap::AKEYCODE_A, Some(Consumer::Gpui)));
        assert!(presses.press(keymap::AKEYCODE_B, None));

        assert_eq!(presses.release(keymap::AKEYCODE_B), None);
        assert_eq!(presses.release(keymap::AKEYCODE_A), Some(Consumer::Gpui));
    }

    #[test]
    fn back_action_press_is_answered_by_its_release() {
        let back = keymap::AKEYCODE_BACK;
        let mut presses = KeyPresses::default();
        assert!(!presses.press(back, Some(Consumer::BackAction)));
        assert_eq!(presses.held_by(back), Some(Consumer::BackAction));
        assert_eq!(presses.release(back), Some(Consumer::BackAction));
        assert_eq!(presses.held_by(back), None);
    }

    #[test]
    fn input_is_handled_when_gpui_stops_it_or_prevents_its_default() {
        let result = |propagate, default_prevented| {
            Some(DispatchEventResult {
                propagate,
                default_prevented,
            })
        };
        assert!(!is_handled(None));
        assert!(!is_handled(result(true, false)));
        assert!(is_handled(result(true, true)));
        assert!(is_handled(result(false, false)));
    }

    fn key_down_event(key: &str, key_char: Option<&str>, modifiers: Modifiers) -> PlatformInput {
        PlatformInput::KeyDown(KeyDownEvent {
            keystroke: Keystroke {
                modifiers,
                key: key.into(),
                key_char: key_char.map(Into::into),
            },
            is_held: false,
            prefer_character_input: false,
        })
    }

    fn let_through() -> DispatchEventResult {
        DispatchEventResult {
            propagate: true,
            default_prevented: false,
        }
    }

    fn stopped() -> DispatchEventResult {
        DispatchEventResult {
            propagate: false,
            default_prevented: false,
        }
    }

    #[test]
    fn an_unbound_character_is_typed() {
        let input = key_down_event("a", Some("a"), Modifiers::none());
        assert_eq!(typed_text(&input, Some(&let_through()), true), Some("a"));
    }

    #[test]
    fn shift_types_the_shifted_character() {
        let input = key_down_event("a", Some("A"), Modifiers::shift());
        assert_eq!(typed_text(&input, Some(&let_through()), true), Some("A"));
    }

    #[test]
    fn a_chord_types_nothing() {
        let chords = [
            Modifiers::control(),
            Modifiers {
                control: true,
                shift: true,
                ..Modifiers::none()
            },
            Modifiers {
                alt: true,
                ..Modifiers::none()
            },
            Modifiers {
                platform: true,
                ..Modifiers::none()
            },
        ];
        for modifiers in chords {
            let input = key_down_event("c", Some("c"), modifiers);
            assert_eq!(
                typed_text(&input, Some(&let_through()), true),
                None,
                "{modifiers:?}"
            );
        }
    }

    #[test]
    fn a_press_the_app_stopped_types_nothing() {
        let input = key_down_event("a", Some("a"), Modifiers::none());
        assert_eq!(typed_text(&input, Some(&stopped()), true), None);
    }

    #[test]
    fn a_press_with_no_input_handler_falls_through() {
        let input = key_down_event("a", Some("a"), Modifiers::none());
        assert_eq!(typed_text(&input, Some(&let_through()), false), None);
    }

    #[test]
    fn a_press_with_no_callback_is_let_through() {
        let input = key_down_event("a", Some("a"), Modifiers::none());
        assert_eq!(typed_text(&input, None, true), Some("a"));
    }

    #[test]
    fn only_key_down_types() {
        let input = key_input(&key(
            keymap::AKEYCODE_A,
            AKEY_EVENT_ACTION_UP,
            0,
            'a' as u32,
        ))
        .expect("a key up");
        assert_eq!(typed_text(&input, Some(&let_through()), true), None);
    }

    #[test]
    fn space_types_a_space_from_the_key_event() {
        let input = key_input(&key(
            keymap::AKEYCODE_SPACE,
            AKEY_EVENT_ACTION_DOWN,
            0,
            ' ' as u32,
        ))
        .expect("a key down");
        assert_eq!(typed_text(&input, Some(&let_through()), true), Some(" "));
    }

    #[test]
    fn enter_tab_and_backspace_fall_through_to_the_system() {
        // The keymap gives these keys no key_char, so no text is typed for them.
        for (key_code, unicode_char) in [
            (keymap::AKEYCODE_ENTER, '\n'),
            (keymap::AKEYCODE_TAB, '\t'),
            (keymap::AKEYCODE_DEL, '\u{8}'),
        ] {
            let input = key_input(&key(
                key_code,
                AKEY_EVENT_ACTION_DOWN,
                0,
                unicode_char as u32,
            ))
            .expect("a key down");
            assert_eq!(
                typed_text(&input, Some(&let_through()), true),
                None,
                "key {key_code}"
            );
        }
    }
}
