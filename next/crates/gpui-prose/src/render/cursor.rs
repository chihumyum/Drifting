//! The caret, drawn over the editor. It owns the blink timer and notifies only
//! itself, so the paragraphs (a cached view) are replayed, not rebuilt: a blink
//! repaints a 2 px quad instead of every paragraph. While selected text is
//! dragged, the place it would go is drawn here too: a caret that does not
//! blink (`input/mouse.rs`).

use std::{cell::Cell, rc::Rc, time::Duration};

use gpui::{
    Bounds, ContentMask, Context, FocusHandle, Hsla, IntoElement, ParentElement, Pixels, Render,
    Styled, Task, Window, canvas, div, fill,
};

pub struct CursorLayer {
    pub(crate) rect: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(crate) color: Hsla,
    pub(crate) blink: Option<Duration>,
    /// Where dragged text would be dropped (window coordinates).
    drop: Option<Bounds<Pixels>>,
    /// The text's. Its caret moves without the keyboard too (its page is
    /// built again or comes back, a finger selects, the text changes
    /// elsewhere): none shows where nothing can be typed.
    keyboard: FocusHandle,
    visible: bool,
    epoch: u64,
    _task: Option<Task<()>>,
}

impl CursorLayer {
    /// Changes the caret colour (a new theme).
    pub fn set_color(&mut self, color: Hsla, cx: &mut Context<Self>) {
        self.color = color;
        cx.notify();
    }

    pub(crate) fn new(
        keyboard: FocusHandle,
        rect: Rc<Cell<Option<Bounds<Pixels>>>>,
        color: Hsla,
        blink: Option<Duration>,
    ) -> CursorLayer {
        CursorLayer {
            rect,
            color,
            blink,
            drop: None,
            keyboard,
            visible: false,
            epoch: 0,
            _task: None,
        }
    }

    /// Shows the caret and restarts the blink.
    pub(crate) fn restart(&mut self, cx: &mut Context<Self>) {
        self.visible = true;
        self.epoch += 1;
        let epoch = self.epoch;
        self._task = self.blink.map(|interval| {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(interval).await;
                    let alive = this
                        .update(cx, |this, cx| {
                            if this.epoch != epoch {
                                return false;
                            }
                            this.visible = !this.visible;
                            cx.notify();
                            true
                        })
                        .unwrap_or(false);
                    if !alive {
                        break;
                    }
                }
            })
        });
        cx.notify();
    }

    /// Shows the drop caret of a text drag at `rect`, or hides it (`None`).
    pub(crate) fn set_drop(&mut self, rect: Option<Bounds<Pixels>>, cx: &mut Context<Self>) {
        if self.drop != rect {
            self.drop = rect;
            cx.notify();
        }
    }

    /// Where the drop caret of a text drag is drawn, if anywhere.
    pub fn drop_caret(&self) -> Option<Bounds<Pixels>> {
        self.drop
    }

    /// Changes the blink half-period (`None`: a solid caret) and restarts.
    pub fn set_blink(&mut self, blink: Option<Duration>, cx: &mut Context<Self>) {
        self.blink = blink;
        self.restart(cx);
    }

    /// Whether the caret is there to blink, in this half of it or not.
    #[doc(hidden)]
    pub fn shows(&self, window: &Window) -> bool {
        (self.visible || self._task.is_some()) && self.keyboard.is_focused(window)
    }

    /// Hides the caret (the editor lost focus).
    pub(crate) fn stop(&mut self, cx: &mut Context<Self>) {
        self.epoch += 1;
        self._task = None;
        self.visible = false;
        cx.notify();
    }
}

impl Render for CursorLayer {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let (rect, color, drop) = (self.rect.clone(), self.color, self.drop);
        let visible = self.visible && self.keyboard.is_focused(window);
        div().absolute().top_0().left_0().size_full().child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    window.with_content_mask(Some(ContentMask { bounds }), |window| {
                        if let (true, Some(caret)) = (visible, rect.get()) {
                            window.paint_quad(fill(caret, color));
                        }
                        if let Some(drop) = drop {
                            window.paint_quad(fill(drop, color));
                        }
                    });
                },
            )
            .size_full(),
        )
    }
}
