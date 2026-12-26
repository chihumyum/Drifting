//! A field under a finger, where the system has a menu for text
//! ([`crate::text_menu`]): a tap where the caret already stands, or on the
//! selected words, asks for it; so does a held finger, and a double tap over
//! the word it selects.

use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    Bounds, Context, DispatchPhase, Entity, FocusHandle, HitboxBehavior, IntoElement,
    LongPressEvent, MouseDownEvent, Pixels, Point, Styled as _, TouchPhase, Window, canvas,
};

use super::LineComposer;
use super::field::{Copy, Cut, Paste, SelectAll};
use crate::text_menu::{self, Edit, Item, Menu};

/// The keyboard is on its way and the page goes with it: the menu waits for
/// both.
const KEYBOARD: Duration = Duration::from_millis(450);

/// The finger held on a field, while it is down.
#[derive(Default)]
pub(super) struct Held(Option<Wait>);

/// How long the menu waits once the finger lifts.
type Wait = Option<Duration>;

/// What the menu needs of a field.
pub(super) trait Field: Sized + 'static {
    fn focus(&self) -> &FocusHandle;
    fn held(&mut self) -> &mut Held;
    fn composer(&self) -> &LineComposer;
    /// Its text is not for copying.
    fn is_secret(&self) -> bool;
    fn is_locked(&self) -> bool;
    /// The offset under a window position.
    fn offset_under(&self, position: Point<Pixels>) -> Option<usize>;
    /// Where `range` stands in the window; empty: the caret there.
    fn place(&self, range: Range<usize>) -> Option<Bounds<Pixels>>;
    /// The caret goes to `offset`.
    fn put_caret(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>);
}

/// A press a finger made, before the field takes it: whether it was for the
/// menu alone, and the field leaves it.
pub(super) fn tapped<F: Field>(
    field: &F,
    event: &MouseDownEvent,
    window: &mut Window,
    cx: &mut Context<F>,
) -> bool {
    if !text_menu::has(cx) || field.is_locked() || field.composer().is_composing() {
        return false;
    }
    if event.click_count > 1 {
        // The word is selected first.
        later(None, window, cx);
        return false;
    }
    let selected = field.composer().selection();
    let again = field.focus().is_focused(window)
        && field
            .offset_under(event.position)
            .is_some_and(|at| touches(&selected, at));
    if again && !text_menu::up(cx) {
        offer(field, window, cx);
    }
    again
}

/// Whether a finger at `at` is on `selected`: in it, or on the caret.
fn touches(selected: &Range<usize>, at: usize) -> bool {
    if selected.is_empty() {
        at == selected.start
    } else {
        selected.start <= at && at <= selected.end
    }
}

/// Asks for the menu over what is selected, or the caret.
fn offer<F: Field>(field: &F, window: &mut Window, cx: &mut Context<F>) {
    let selected = field.composer().selection();
    let Some(over) = field.place(selected.clone()) else {
        return;
    };
    let mut items = Vec::new();
    if selected.is_empty() {
        items.push(Edit::Paste);
        if !field.composer().text().is_empty() {
            items.push(Edit::SelectAll);
        }
    } else {
        if !field.is_secret() {
            items.extend([Edit::Cut, Edit::Copy]);
        }
        items.push(Edit::Paste);
    }
    let focus = field.focus().clone();
    let this = cx.weak_entity();
    let take = {
        let items = items.clone();
        move |ix: usize, window: &mut Window, cx: &mut gpui::App| match items.get(ix) {
            Some(Edit::Cut) => focus.dispatch_action(&Cut, window, cx),
            Some(Edit::Copy) => focus.dispatch_action(&Copy, window, cx),
            Some(Edit::Paste) => focus.dispatch_action(&Paste, window, cx),
            Some(Edit::SelectAll) => {
                focus.dispatch_action(&SelectAll, window, cx);
                this.update(cx, |_, cx| later(None, window, cx)).ok();
            }
            None => {}
        }
    };
    let menu = Menu {
        items: items.into_iter().map(Item::Edit).collect(),
        over,
        take: Rc::new(take),
    };
    text_menu::show(menu, window, cx);
}

/// [`offer`], once this event is over, or after `wait`.
fn later<F: Field>(wait: Wait, window: &mut Window, cx: &mut Context<F>) {
    match wait {
        None => cx.defer_in(window, |field, window, cx| offer(field, window, cx)),
        Some(wait) => cx
            .spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(wait).await;
                this.update_in(cx, |field, window, cx| {
                    if field.focus().is_focused(window) {
                        offer(field, window, cx);
                    }
                })
                .ok();
            })
            .detach(),
    }
}

/// Laid in a field (`relative`): a finger held on it. The caret comes where
/// it is held (selected words under it stay), and the menu as it lifts.
pub(super) fn held<F: Field>(field: Entity<F>) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            window.on_mouse_event(move |e: &LongPressEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let ours = if e.phase == TouchPhase::Started {
                    hitbox.is_hovered(window)
                        && field.update(cx, |field, cx| take_hold(field, e, window, cx))
                } else {
                    field.update(cx, |field, cx| let_go(field, e.phase, window, cx))
                };
                if ours {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

fn take_hold<F: Field>(
    field: &mut F,
    e: &LongPressEvent,
    window: &mut Window,
    cx: &mut Context<F>,
) -> bool {
    if field.is_locked() || field.composer().is_composing() {
        return false;
    }
    let focus = field.focus().clone();
    let writing = focus.is_focused(window);
    window.focus(&focus, cx);
    let selected = field.composer().selection();
    if let Some(at) = field.offset_under(e.start_position)
        && (selected.is_empty() || !touches(&selected, at))
    {
        field.put_caret(at, window, cx);
    }
    field.held().0 = Some((!writing).then_some(KEYBOARD));
    true
}

fn let_go<F: Field>(
    field: &mut F,
    phase: TouchPhase,
    window: &mut Window,
    cx: &mut Context<F>,
) -> bool {
    let Some(wait) = field.held().0 else {
        return false;
    };
    if phase != TouchPhase::Moved {
        field.held().0 = None;
        if phase == TouchPhase::Ended {
            later(wait, window, cx);
        }
    }
    true
}
