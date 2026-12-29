//! A finger on the text (a phone): what a host turns on with
//! [`ProseEditor::set_touch`]. A tap is a click (`mouse.rs`: GPUI makes the
//! press and the release of it as the finger lifts, so a pan never selects),
//! and asks for the system's keyboard. What a pointer drags, a finger holds:
//!
//! - held on the text ([`ProseEditor::hold_at`], the host's to call: a held
//!   name may be its own business), the sentence there is selected
//!   ([`segment::sentence_range`]), and grows as the held finger moves on;
//! - a held selection does not need the keyboard: the editor is not focused
//!   by it, and the next tap only lets it go;
//! - the selection carries a handle at each end, dragged by the finger that
//!   lands on it before that finger can scroll (`TouchDragEvent`).

use std::ops::Range;

use gpui::{
    Bounds, Context, DispatchPhase, Entity, HitboxBehavior, Hsla, IntoElement, Pixels, Point,
    Styled as _, TouchDragEvent, TouchPhase, Window, canvas, fill, point, px, size,
};

use super::Selection;
use super::actions::{Copy, SetBody, SetH1, SetH2, SetH3};
use crate::{
    EditorEvent, ProseEditor,
    layout::{Affinity, BookPos},
    text::{BlockKind, segment},
};

/// A handle's knob, and how far from it a finger still takes it.
const KNOB: f32 = 11.;
const REACH: f32 = 24.;
/// The bar at the selection's edge.
const STEM: f32 = 2.;

/// The input layer's touch state.
#[derive(Default)]
pub(crate) struct TouchState {
    /// The host draws for a finger.
    pub on: bool,
    /// The selection a held finger (or a handle) made; it is held while it
    /// is still the selection.
    held: Option<Selection>,
    /// What the held finger selected first: the selection keeps all of it.
    first: Option<(usize, Range<usize>)>,
    /// The handle a finger drags.
    handle: Option<HandleDrag>,
    /// What covers the top and the bottom of the page (the keyboard and
    /// what stands on it): the caret is kept clear of it.
    pub covered: (Pixels, Pixels),
}

/// A handle being dragged: the end it moves was drawn at `end` when the
/// finger landed at `finger`, and follows it by the difference, so the
/// finger does not cover the words it reaches for.
#[derive(Clone, Copy, Debug)]
struct HandleDrag {
    end: Point<Pixels>,
    finger: Point<Pixels>,
}

#[cfg(test)]
impl TouchState {
    /// No finger holds the text or a handle.
    pub(crate) fn is_still(&self) -> bool {
        self.first.is_none() && self.handle.is_none()
    }
}

impl ProseEditor {
    /// Whether the text is under a finger (a phone): taps ask for the
    /// keyboard, a selection has handles.
    pub fn set_touch(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.input.touch.on != on {
            self.input.touch.on = on;
            let focus = on.then(|| self.focus.clone());
            self.cursor_layer
                .update(cx, |layer, _| layer.only_with = focus);
            cx.notify();
        }
    }

    pub fn touch(&self) -> bool {
        self.input.touch.on
    }

    /// How much of the page's top and bottom something covers (the tabs over
    /// it; a phone's status bar, its keyboard and the row on it). The caret
    /// stays clear of it: when the cover changes over a caret that has the
    /// keyboard, the page goes to it.
    pub fn set_covered(
        &mut self,
        top: Pixels,
        bottom: Pixels,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let before = std::mem::replace(&mut self.input.touch.covered, (top, bottom));
        if before == (top, bottom) {
            return;
        }
        if self.focus.is_focused(window) && self.selection.is_empty() {
            self.reveal_cursor();
        }
        cx.notify();
    }

    /// An editor built again in the place of `before` (a host's whole-book
    /// view when a chapter came or went): the page is covered as it was, so
    /// being told of it again does not take the reader to the caret.
    pub fn covered_as(&mut self, before: &ProseEditor) {
        self.input.touch.covered = before.input.touch.covered;
    }

    /// The text position under a window position; `None` off the painted
    /// paragraphs, and on one that is no text (an embed, a rule).
    pub fn text_at(&mut self, position: Point<Pixels>) -> Option<BookPos> {
        {
            let frame = self.frame.borrow();
            let painted = frame.lines.iter().find(|p| p.bounds.contains(&position))?;
            let doc = &self.book.chapters.get(painted.chapter)?.doc;
            let line = doc.line(painted.line);
            if line.embed().is_some() || line.block.get(crate::schema::block::RULE).is_some() {
                return None;
            }
        }
        self.hit_test(position)
            .map(|(chapter, offset)| BookPos { chapter, offset })
    }

    /// The sentence around `offset`: what a held finger selects.
    pub fn sentence_range_at(&mut self, chapter: usize, offset: usize) -> Range<usize> {
        let doc = &mut self.book.chapters[chapter].doc;
        let (line, inner) = doc.locate(offset);
        let start = doc.line_start(line);
        let line = doc.line(line);
        let sentence = segment::sentence_range(&line.text, line.byte_of_char(inner));
        start + line.char_of_byte(sentence.start)..start + line.char_of_byte(sentence.end)
    }

    /// A finger held at a window position: the sentence there is selected.
    /// Returns whether there was one (nothing is done where there is not).
    pub fn hold_at(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(at) = self.text_at(position) else {
            return false;
        };
        let range = self.sentence_range_at(at.chapter, at.offset);
        if range.is_empty() {
            return false;
        }
        self.drop_composition_on_press(window, cx);
        self.input.touch.first = Some((at.chapter, range.clone()));
        self.select_held(Selection::new(at.chapter, range.start, range.end), cx);
        true
    }

    /// The held finger moved on: the selection reaches to it, keeping all of
    /// what it selected first.
    pub fn hold_moved(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some((chapter, first)) = self.input.touch.first.clone() else {
            return;
        };
        let Some((to_chapter, to)) = self.hit_test(position) else {
            return;
        };
        let pos = |chapter, offset| BookPos { chapter, offset };
        let sel = if pos(to_chapter, to) < pos(chapter, first.start) {
            Selection::across(pos(chapter, first.end), pos(to_chapter, to))
        } else if pos(to_chapter, to) > pos(chapter, first.end) {
            Selection::across(pos(chapter, first.start), pos(to_chapter, to))
        } else {
            Selection::new(chapter, first.start, first.end)
        };
        if sel != self.selection {
            self.select_held(sel, cx);
        }
    }

    /// The held finger lifted.
    pub fn hold_ended(&mut self) {
        self.input.touch.first = None;
    }

    /// Selects `sel` as a finger does: it stands without the keyboard.
    fn select_held(&mut self, sel: Selection, cx: &mut Context<Self>) {
        self.set_selection_with(sel, false, cx);
        self.input.touch.held = Some(self.selection);
    }

    /// Whether the selection is one a finger made and still holds (it stands
    /// without the keyboard).
    pub fn holds_selection(&self) -> bool {
        !self.selection.is_empty() && self.input.touch.held == Some(self.selection)
    }

    /// Lets the selection go: a caret where it ended.
    pub fn drop_selection(&mut self, cx: &mut Context<Self>) {
        self.input.touch.held = None;
        if !self.selection.is_empty() {
            let end = self.selection.end();
            self.set_selection_with(Selection::caret(end.chapter, end.offset), false, cx);
        }
    }

    /// A tap while the text does not have the keyboard: one that only lets a
    /// held selection go. Returns whether it was.
    pub(crate) fn tap_drops_selection(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        if !self.input.touch.on || self.focus.is_focused(window) || !self.holds_selection() {
            return false;
        }
        self.drop_selection(cx);
        true
    }

    /// Copies the selection's words, as the copy command does.
    pub fn copy_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.on_copy(&Copy, window, cx);
    }

    /// Makes the selected paragraphs `kind`, as its command does (a held
    /// selection has no focus for a command to reach).
    pub fn set_paragraphs(&mut self, kind: BlockKind, window: &mut Window, cx: &mut Context<Self>) {
        match kind {
            BlockKind::Body => self.on_set_body(&SetBody, window, cx),
            BlockKind::H1 => self.on_set_h1(&SetH1, window, cx),
            BlockKind::H2 => self.on_set_h2(&SetH2, window, cx),
            BlockKind::H3 => self.on_set_h3(&SetH3, window, cx),
        }
    }

    /// After an edit that leaves the words selected (a format): the
    /// selection is still the finger's.
    pub fn keep_held(&mut self) {
        if !self.selection.is_empty() {
            self.input.touch.held = Some(self.selection);
        }
    }

    // ----- the handles ------------------------------------------------------------

    /// The selection's edge at `at`, as tall as its row, from the lines as
    /// painted.
    fn edge_at(&self, at: BookPos, affinity: Affinity) -> Option<Bounds<Pixels>> {
        let doc = &self.book.chapters.get(at.chapter)?.doc;
        let (line, inner) = doc.locate(at.offset);
        let frame = self.frame.borrow();
        let painted = frame.get(at.chapter, line)?;
        let byte = doc.line(line).byte_of_char(inner);
        let p = painted
            .layout
            .point_for_byte(byte, affinity, painted.line_height);
        Some(Bounds::new(
            painted.origin + p,
            size(px(0.), painted.line_height),
        ))
    }

    /// The selection's two edges on screen (window coordinates), the earlier
    /// first; `None` for one that is not painted, and for both while the
    /// selection has no handles.
    pub fn handles(&self, window: &Window) -> [Option<Bounds<Pixels>>; 2] {
        let shown = self.input.touch.on
            && !self.selection.is_empty()
            && self.composition.is_none()
            && (self.focus.is_focused(window) || self.holds_selection());
        if !shown {
            return [None, None];
        }
        [
            self.edge_at(self.selection.start(), Affinity::Downstream),
            self.edge_at(self.selection.end(), Affinity::Upstream),
        ]
    }

    /// The selected words as painted, a box per row, in the window.
    fn selection_boxes(&self) -> Vec<Bounds<Pixels>> {
        let (from, to) = (self.selection.start(), self.selection.end());
        let frame = self.frame.borrow();
        let mut boxes = Vec::new();
        for painted in &frame.lines {
            let Some(chapter) = self.book.chapters.get(painted.chapter) else {
                continue;
            };
            let line = chapter.doc.line(painted.line);
            let start = chapter.doc.line_start(painted.line);
            let at = |offset| BookPos {
                chapter: painted.chapter,
                offset,
            };
            let first = at(start).max(from);
            let last = at(start + line.chars).min(to);
            if first.chapter != last.chapter || first >= last {
                continue;
            }
            let bytes =
                line.byte_of_char(first.offset - start)..line.byte_of_char(last.offset - start);
            boxes.extend(
                painted
                    .layout
                    .selection_rects(bytes, false, painted.line_height)
                    .into_iter()
                    .map(|row| row + painted.origin),
            );
        }
        boxes
    }

    /// Whether a window position is on the selected words.
    pub fn is_selected_at(&self, position: Point<Pixels>) -> bool {
        self.selection_boxes()
            .iter()
            .any(|row| row.contains(&position))
    }

    /// Where the selected words (with their handles) or the caret stand, as
    /// far as the page shows them: what is said about them stands clear of
    /// it. `None` when they are scrolled away.
    pub fn selection_place(&self, window: &Window) -> Option<Bounds<Pixels>> {
        let place = if self.selection.is_empty() {
            self.edge_at(self.selection.start(), Affinity::Downstream)?
        } else {
            let words = self
                .selection_boxes()
                .into_iter()
                .reduce(|all, row| all.union(&row))?;
            words.extend(gpui::Edges {
                top: px(KNOB),
                bottom: px(KNOB),
                ..Default::default()
            })
        };
        let (head, foot) = self.input.touch.covered;
        let shown = Bounds::from_corners(
            point(px(0.), head),
            point(
                window.viewport_size().width,
                window.viewport_size().height - foot,
            ),
        );
        let place = place.intersect(&shown);
        (place.size.height > px(0.)).then_some(place)
    }

    /// The handle a finger landing at `position` takes: 0 the start's, 1 the
    /// end's (the nearer one where both are in reach).
    fn handle_under(&self, position: Point<Pixels>, window: &Window) -> Option<usize> {
        let edges = self.handles(window);
        let near = |which: usize| {
            let edge = edges[which]?;
            let to_knob = distance(position, knob(which, edge));
            let on_stem = f32::from((position.x - edge.left()).abs()) <= REACH / 2.
                && position.y >= edge.top()
                && position.y <= edge.bottom();
            (to_knob <= REACH || on_stem).then_some(to_knob)
        };
        match (near(0), near(1)) {
            (Some(start), Some(end)) => Some(usize::from(end < start)),
            (Some(_), None) => Some(0),
            (None, Some(_)) => Some(1),
            (None, None) => None,
        }
    }

    /// A finger landed at `position`: whether it took a handle.
    fn take_handle(
        &mut self,
        position: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(which) = self.handle_under(position, window) else {
            return false;
        };
        let Some(edge) = self.handles(window)[which] else {
            return false;
        };
        // The other end stays; this one is the head.
        let (start, end) = (self.selection.start(), self.selection.end());
        let sel = if which == 0 {
            Selection::across(end, start)
        } else {
            Selection::across(start, end)
        };
        self.input.touch.handle = Some(HandleDrag {
            end: edge.center(),
            finger: position,
        });
        self.select_held(sel, cx);
        true
    }

    /// The finger on a handle is at `position` now.
    fn drag_handle(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(drag) = self.input.touch.handle else {
            return;
        };
        let Some((chapter, offset)) = self.hit_test(drag.end + (position - drag.finger)) else {
            return;
        };
        let to = BookPos { chapter, offset };
        let anchor = self.selection.anchor_pos();
        // Something stays selected.
        if to == anchor || to == self.selection.head_pos() {
            return;
        }
        self.select_held(Selection::across(anchor, to), cx);
    }
}

/// Where the knob of handle `which` sits: above the start's edge, below the
/// end's.
fn knob(which: usize, edge: Bounds<Pixels>) -> Point<Pixels> {
    let half = px(KNOB / 2.);
    let y = if which == 0 {
        edge.top() - half
    } else {
        edge.bottom() + half
    };
    point(edge.left(), y)
}

fn distance(a: Point<Pixels>, b: Point<Pixels>) -> f32 {
    f32::from(a.x - b.x).hypot(f32::from(a.y - b.y))
}

/// The handles of `editor`'s selection, over its text: drawn from the lines
/// just painted, and taken by a finger before it scrolls.
pub(crate) fn handles(editor: Entity<ProseEditor>, color: Hsla) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, cx| {
            for (which, edge) in editor.read(cx).handles(window).into_iter().enumerate() {
                let Some(edge) = edge else { continue };
                window.paint_quad(fill(
                    Bounds::new(
                        point(edge.left() - px(STEM / 2.), edge.top()),
                        size(px(STEM), edge.size.height),
                    ),
                    color,
                ));
                let ball = Bounds::centered_at(knob(which, edge), size(px(KNOB), px(KNOB)));
                window.paint_quad(fill(ball, color).corner_radii(px(KNOB / 2.)));
            }
            let editor = editor.clone();
            window.on_mouse_event(move |e: &TouchDragEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                if e.phase == TouchPhase::Started {
                    if hitbox.is_hovered(window)
                        && editor.update(cx, |p, cx| p.take_handle(e.start_position, window, cx))
                    {
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                } else if editor.read(cx).input.touch.handle.is_some() {
                    editor.update(cx, |p, cx| {
                        if e.phase == TouchPhase::Moved {
                            p.drag_handle(e.position, cx);
                        } else {
                            p.input.touch.handle = None;
                            cx.emit(EditorEvent::HandleLeft);
                        }
                    });
                    cx.stop_propagation();
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}
