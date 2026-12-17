//! Read-only text a pointer can select and copy (M31, 2026-12-17: the
//! Agent's replies and the author's own messages, as the 0.1 client's web
//! page let them be).
//!
//! The words of a group (one message) are flattened into pieces in reading
//! order: a paragraph, a list item, a table cell is one piece, drawn by one
//! [`selectable`] element. A selection is two [`TextPoint`]s, each a piece's
//! number and a byte offset in its text. [`TextSelection`] holds a view's one
//! selection (in one group at a time) and what that group's pieces looked
//! like when last drawn: a drag finds the point under the pointer across the
//! pieces, a copy reads their words.
//!
//! - A press starts a selection and a drag extends it across the group; a
//!   double press selects a word (a drag then goes by words), a triple press
//!   the piece; Shift and a press extend the selection.
//! - [`TextSelection::copy`] puts plain text on the clipboard: pieces joined
//!   by their [`Joint`], icons left out. The host binds the key and takes
//!   the focus handle into its tree (`track_focus`), so the key reaches it.
//! - A press on a link opens it and selects nothing.
//! - The selection is an input's: the accent's wash, fainter while the
//!   host's focus is elsewhere.
//!
//! Without [`SelectableText::in_selection`] the element is styled text with
//! links that wraps by the writing rules ([`crate::text::wrapped`]'s).

use std::{cell::RefCell, collections::BTreeMap, ops::Range, rc::Rc};

use gpui::{
    App, AvailableSpace, Bounds, ClipboardItem, CursorStyle, DispatchPhase, ElementId, FocusHandle,
    GlobalElementId, HighlightStyle, Hitbox, HitboxBehavior, Hsla, InspectorElementId, LayoutId,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ShapedLine,
    SharedString, Style, TextAlign, TextRun, TextStyle, TransformationMatrix, Window, fill, point,
    px, relative, size,
};
use prose_linebreak as linebreak;

use crate::{
    input::ime::word_range,
    linked::stroke_under,
    sand::{self, Icon, SandMask},
    text::{Paragraph, shape},
    theme::Theme,
    tokens::radius,
};

/// A place in a group's text: which piece, and the byte in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TextPoint {
    pub piece: usize,
    pub byte: usize,
}

/// What comes before a piece when a selection that reaches it from the piece
/// before is copied.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Joint {
    /// A new block (paragraph, heading, list, table): a blank line.
    #[default]
    Block,
    /// The next item of a list, the next row of a table: a line break.
    Line,
    /// The next cell of a table row: a tab.
    Cell,
}

impl Joint {
    fn text(self) -> &'static str {
        match self {
            Joint::Block => "\n\n",
            Joint::Line => "\n",
            Joint::Cell => "\t",
        }
    }
}

/// How a drag extends the selection: by characters, or by whole words after
/// a double press (from the word it pressed).
#[derive(Clone, Debug, PartialEq)]
enum Unit {
    Char,
    Word(TextPoint, TextPoint),
}

/// The drag a press began: the piece pressed, which follows the pointer.
#[derive(Clone, Debug)]
struct Drag {
    owner: usize,
    unit: Unit,
}

#[derive(Default)]
struct State {
    group: Option<SharedString>,
    anchor: TextPoint,
    head: TextPoint,
    drag: Option<Drag>,
    /// The group's pieces as last drawn, by number.
    pieces: BTreeMap<usize, Rc<Laid>>,
}

impl State {
    fn ordered(&self) -> (TextPoint, TextPoint) {
        if self.anchor <= self.head {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }

    /// The point of the group's text nearest `position`.
    fn point_at(&self, position: Point<Pixels>) -> Option<TextPoint> {
        self.pieces
            .iter()
            .min_by(|(_, a), (_, b)| a.distance(position).total_cmp(&b.distance(position)))
            .map(|(&piece, laid)| TextPoint {
                piece,
                byte: laid.byte_at(position),
            })
    }

    fn word_at(&self, at: TextPoint) -> Range<usize> {
        self.pieces
            .get(&at.piece)
            .map_or(at.byte..at.byte, |laid| word_range(&laid.text, at.byte))
    }

    /// Where a drag to `position` puts the selection's ends.
    fn drag_to(&mut self, position: Point<Pixels>, unit: &Unit) {
        let Some(at) = self.point_at(position) else {
            return;
        };
        match unit {
            Unit::Char => self.head = at,
            Unit::Word(start, end) => {
                let word = self.word_at(at);
                if at >= *start {
                    self.anchor = *start;
                    self.head = TextPoint {
                        piece: at.piece,
                        byte: word.end.max(at.byte),
                    };
                } else {
                    self.anchor = *end;
                    self.head = TextPoint {
                        piece: at.piece,
                        byte: word.start.min(at.byte),
                    };
                }
            }
        }
    }
}

/// A view's selection over its read-only text; see the module notes.
#[derive(Clone)]
pub struct TextSelection {
    focus: FocusHandle,
    state: Rc<RefCell<State>>,
}

impl TextSelection {
    /// A selection the host's `focus` stands for: a press in its text
    /// focuses it, and the host takes the copy key there.
    pub fn new(focus: FocusHandle) -> Self {
        Self {
            focus,
            state: Rc::default(),
        }
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    /// Selects nothing (a press outside the text, another conversation).
    pub fn clear(&self) {
        let mut state = self.state.borrow_mut();
        state.group = None;
        state.drag = None;
        state.pieces.clear();
    }

    /// The selected words as plain text, if any are selected.
    pub fn selected_text(&self) -> Option<String> {
        let state = self.state.borrow();
        state.group.as_ref()?;
        let (start, end) = state.ordered();
        if start == end {
            return None;
        }
        let mut out = String::new();
        for (&ix, laid) in state.pieces.range(start.piece..=end.piece) {
            if ix != start.piece {
                out.push_str(laid.joint.text());
            }
            let from = if ix == start.piece { start.byte } else { 0 };
            let to = if ix == end.piece {
                end.byte
            } else {
                laid.text.len()
            };
            laid.copy_into(from..to, &mut out);
        }
        (!out.is_empty()).then_some(out)
    }

    /// Puts the selection on the clipboard; false when nothing is selected.
    pub fn copy(&self, cx: &mut App) -> bool {
        match self.selected_text() {
            Some(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                true
            }
            None => false,
        }
    }

    /// Which of `group`'s bytes in `piece` are selected.
    fn selected_in(&self, group: &SharedString, piece: usize, len: usize) -> Option<Range<usize>> {
        let state = self.state.borrow();
        if state.group.as_ref() != Some(group) {
            return None;
        }
        let (start, end) = state.ordered();
        if start == end || piece < start.piece || piece > end.piece {
            return None;
        }
        let from = if piece == start.piece { start.byte } else { 0 };
        let to = if piece == end.piece { end.byte } else { len };
        (from < to).then_some(from..to.min(len))
    }

    fn press(&self, group: &SharedString, laid: &Rc<Laid>, piece: usize, event: &MouseDownEvent) {
        let mut state = self.state.borrow_mut();
        let at = TextPoint {
            piece,
            byte: laid.byte_at(event.position),
        };
        let same = state.group.as_ref() == Some(group);
        if !same {
            state.group = Some(group.clone());
            state.pieces.clear();
            state.anchor = at;
        }
        state.pieces.insert(piece, laid.clone());
        let unit = if event.modifiers.shift && same {
            Unit::Char
        } else {
            match event.click_count {
                0 | 1 => {
                    state.anchor = at;
                    Unit::Char
                }
                2 => {
                    let word = word_range(&laid.text, at.byte);
                    let (start, end) = (
                        TextPoint {
                            piece,
                            byte: word.start,
                        },
                        TextPoint {
                            piece,
                            byte: word.end,
                        },
                    );
                    state.anchor = start;
                    state.head = end;
                    state.drag = Some(Drag {
                        owner: piece,
                        unit: Unit::Word(start, end),
                    });
                    return;
                }
                _ => {
                    state.anchor = TextPoint { piece, byte: 0 };
                    state.head = TextPoint {
                        piece,
                        byte: laid.text.len(),
                    };
                    state.drag = None;
                    return;
                }
            }
        };
        state.head = at;
        state.drag = Some(Drag { owner: piece, unit });
    }
}

/// One drawn row of a piece: its bytes, the x its stretch of the
/// paragraph's line starts at, and its top in the window.
struct Row {
    top: Pixels,
    para: usize,
    range: Range<usize>,
    x0: Pixels,
}

/// What a piece looked like when last drawn, for finding a point in it and
/// copying from it.
struct Laid {
    text: SharedString,
    joint: Joint,
    /// Byte ranges drawn as icons: not words, not copied.
    skip: Vec<Range<usize>>,
    bounds: Bounds<Pixels>,
    line_height: Pixels,
    /// Each paragraph's start and its line.
    lines: Vec<(usize, ShapedLine)>,
    rows: Vec<Row>,
}

impl Laid {
    fn distance(&self, p: Point<Pixels>) -> f32 {
        let dx = (self.bounds.left() - p.x)
            .max(p.x - self.bounds.right())
            .max(px(0.));
        let dy = (self.bounds.top() - p.y)
            .max(p.y - self.bounds.bottom())
            .max(px(0.));
        f32::from(dx).hypot(f32::from(dy))
    }

    /// The byte nearest `p`: on the row at its height (the first above the
    /// text, the last below it).
    fn byte_at(&self, p: Point<Pixels>) -> usize {
        let Some(row) = self
            .rows
            .iter()
            .find(|r| p.y < r.top + self.line_height)
            .or(self.rows.last())
        else {
            return 0;
        };
        let (start, line) = &self.lines[row.para];
        let x = p.x - self.bounds.left() + row.x0;
        (start + line.closest_index_for_x(x)).clamp(row.range.start, row.range.end)
    }

    /// The rectangles that cover `range` of the text, a row at a time.
    fn quads(&self, range: Range<usize>) -> Vec<Bounds<Pixels>> {
        let mut out = Vec::new();
        for row in &self.rows {
            let (a, b) = (
                range.start.max(row.range.start),
                range.end.min(row.range.end),
            );
            if a >= b {
                continue;
            }
            let (start, line) = &self.lines[row.para];
            let xa = line.x_for_index(a - start) - row.x0;
            let xb = line.x_for_index(b - start) - row.x0;
            out.push(Bounds::new(
                point(self.bounds.left() + xa, row.top),
                size(xb - xa, self.line_height),
            ));
        }
        out
    }

    /// `range` of the text without the icons, onto `out`.
    fn copy_into(&self, range: Range<usize>, out: &mut String) {
        let end = range.end.min(self.text.len());
        let mut at = range.start.min(end);
        for skip in &self.skip {
            if skip.end <= at || skip.start >= end {
                continue;
            }
            out.push_str(text_slice(&self.text, at..skip.start.max(at)));
            at = skip.end.min(end);
        }
        out.push_str(text_slice(&self.text, at..end));
    }
}

/// `text[range]`, its ends moved back to character boundaries.
fn text_slice(text: &str, range: Range<usize>) -> &str {
    let floor = |mut i: usize| {
        i = i.min(text.len());
        while !text.is_char_boundary(i) {
            i -= 1;
        }
        i
    };
    let (a, b) = (floor(range.start), floor(range.end));
    if a < b { &text[a..b] } else { "" }
}

/// What a press on a link does.
pub type OnLink = Rc<dyn Fn(&mut Window, &mut App)>;

struct TextLink {
    range: Range<usize>,
    open: OnLink,
}

/// A piece's place in a group.
struct Member {
    selection: TextSelection,
    group: SharedString,
    piece: usize,
    joint: Joint,
}

/// Read-only text with styles and links, selectable in a group; see the
/// module notes.
pub fn selectable(id: impl Into<ElementId>, text: impl Into<SharedString>) -> SelectableText {
    SelectableText {
        id: id.into(),
        text: text.into(),
        highlights: Vec::new(),
        links: Vec::new(),
        icons: Vec::new(),
        strokes: Vec::new(),
        member: None,
    }
}

pub struct SelectableText {
    id: ElementId,
    text: SharedString,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
    links: Vec<TextLink>,
    icons: Vec<(Range<usize>, Icon, Hsla)>,
    strokes: Vec<Range<usize>>,
    member: Option<Member>,
}

impl SelectableText {
    /// Styles over byte ranges of the text (in order, not overlapping).
    pub fn highlights(
        mut self,
        highlights: impl IntoIterator<Item = (Range<usize>, HighlightStyle)>,
    ) -> Self {
        self.highlights.extend(highlights);
        self
    }

    /// A link over `range`: the pointer becomes a hand over it, the accent's
    /// wash shows under it, a press on it runs `open` (and selects nothing).
    /// Its look is the caller's ([`Self::highlights`]).
    pub fn link(
        mut self,
        range: Range<usize>,
        open: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.links.push(TextLink {
            range,
            open: Rc::new(open),
        });
        self
    }

    /// `icon` in `color` drawn over `range` (spaces that hold its room):
    /// not copied.
    pub fn icon(mut self, range: Range<usize>, icon: Icon, color: Hsla) -> Self {
        self.icons.push((range, icon, color));
        self
    }

    /// The dry sand underline of a link in the prose, in the accent, under
    /// `range` (as [`crate::linked::linked`] draws its links).
    pub fn stroke(mut self, range: Range<usize>) -> Self {
        self.strokes.push(range);
        self
    }

    /// Makes this the `piece`th piece of `group` in `selection`, joined to
    /// the piece before it by `joint`.
    pub fn in_selection(
        mut self,
        selection: &TextSelection,
        group: impl Into<SharedString>,
        piece: usize,
        joint: Joint,
    ) -> Self {
        self.member = Some(Member {
            selection: selection.clone(),
            group: group.into(),
            piece,
            joint,
        });
        self
    }

    fn runs(&self, base: &TextStyle) -> Vec<TextRun> {
        let len = self.text.len();
        let mut out = Vec::new();
        let mut at = 0;
        for (range, style) in &self.highlights {
            let (a, b) = (range.start.max(at).min(len), range.end.min(len));
            if a >= b {
                continue;
            }
            if a > at {
                out.push(base.to_run(a - at));
            }
            out.push(base.clone().highlight(*style).to_run(b - a));
            at = b;
        }
        if len > at || out.is_empty() {
            out.push(base.to_run(len - at));
        }
        out
    }
}

/// Which link the pointer is on and which one a press began on.
#[derive(Default)]
struct Pointer {
    hovered: std::cell::Cell<Option<usize>>,
    pressed: std::cell::Cell<Option<usize>>,
}

/// The paragraphs the layout shaped, at the width it wrapped them to.
#[derive(Clone, Default)]
pub struct Measured(Rc<RefCell<Option<Shaped>>>);

/// One shaping: the wrap width and font size it used, and its paragraphs.
struct Shaped {
    wrap: Option<Pixels>,
    font_size: Pixels,
    paragraphs: Vec<Paragraph>,
}

/// What [`SelectableText`] paints.
pub struct Drawn {
    laid: Rc<Laid>,
    pieces: Vec<(ShapedLine, Pixels)>,
    hitbox: Hitbox,
    /// Each link's stretch on each row.
    segments: Vec<(usize, Bounds<Pixels>, Hitbox)>,
    strokes: Vec<Bounds<Pixels>>,
    icons: Vec<(Bounds<Pixels>, Icon, Hsla)>,
}

impl gpui::Element for SelectableText {
    type RequestLayoutState = Measured;
    type PrepaintState = Drawn;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, Measured) {
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = window.pixel_snap(window.line_height());
        let text = self.text.clone();
        let runs = self.runs(&style);
        let mut layout = Style::default();
        layout.size.width = relative(1.).into();
        let measured = Measured::default();
        let last = measured.clone();
        let id = window.request_measured_layout(layout, move |known, available, window, _| {
            let wrap = known.width.or(match available.width {
                AvailableSpace::Definite(w) => Some(w),
                _ => None,
            });
            let paragraphs = shape(
                &text,
                &runs,
                font_size,
                wrap,
                linebreak::Overflow::Hang,
                window,
            );
            let rows: usize = paragraphs.iter().map(|p| p.breaks.len()).sum();
            let width = wrap.unwrap_or_else(|| {
                paragraphs
                    .iter()
                    .map(|p| p.line.width())
                    .fold(px(0.), |a, b| a.max(b))
            });
            *last.0.borrow_mut() = Some(Shaped {
                wrap,
                font_size,
                paragraphs,
            });
            size(width, line_height * rows.max(1) as f32)
        });
        (id, measured)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        measured: &mut Measured,
        window: &mut Window,
        _: &mut App,
    ) -> Drawn {
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = window.pixel_snap(window.line_height());
        let wrap = Some(bounds.size.width);
        // What the layout shaped at this width, else shaped again.
        let paragraphs = match measured.0.borrow_mut().take() {
            Some(shaped) if shaped.wrap == wrap && shaped.font_size == font_size => {
                shaped.paragraphs
            }
            _ => shape(
                &self.text,
                &self.runs(&style),
                font_size,
                wrap,
                linebreak::Overflow::Hang,
                window,
            ),
        };
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let mut pieces = Vec::new();
        let mut rows = Vec::new();
        let mut segments = Vec::new();
        let mut strokes = Vec::new();
        let mut icons = Vec::new();
        let mut y = bounds.origin.y;
        for (pi, para) in paragraphs.iter().enumerate() {
            let mut cursor = para.line.cursor();
            for (range, x0) in para.breaks.iter() {
                let row = (para.start + range.start)..(para.start + range.end);
                let span = |r: &Range<usize>| {
                    let (a, b) = (r.start.max(row.start), r.end.min(row.end));
                    (a < b).then(|| {
                        let xa = para.line.x_for_index(a - para.start) - *x0;
                        let xb = para.line.x_for_index(b - para.start) - *x0;
                        (bounds.origin.x + xa, bounds.origin.x + xb)
                    })
                };
                for (ix, link) in self.links.iter().enumerate() {
                    if let Some((xa, xb)) = span(&link.range) {
                        let seg = Bounds::new(point(xa, y), size(xb - xa, line_height));
                        let hit = window.insert_hitbox(seg, HitboxBehavior::Normal);
                        segments.push((ix, seg, hit));
                    }
                }
                for stroke in &self.strokes {
                    if let Some((xa, xb)) = span(stroke) {
                        strokes.push(stroke_under(para, xa, xb, y, line_height));
                    }
                }
                for (slot, icon, color) in &self.icons {
                    if let Some((xa, xb)) = span(slot) {
                        let side = px(11.).min(xb - xa).min(line_height);
                        icons.push((
                            Bounds::new(
                                point(xa + px(1.), y + (line_height - side) / 2.),
                                size(side, side),
                            ),
                            *icon,
                            *color,
                        ));
                    }
                }
                pieces.push((cursor.take_until(range.end), y));
                rows.push(Row {
                    top: y,
                    para: pi,
                    range: row,
                    x0: *x0,
                });
                y += line_height;
            }
        }
        let laid = Rc::new(Laid {
            text: self.text.clone(),
            joint: self.member.as_ref().map(|m| m.joint).unwrap_or_default(),
            skip: self.icons.iter().map(|(r, _, _)| r.clone()).collect(),
            bounds,
            line_height,
            lines: paragraphs
                .iter()
                .map(|p: &Paragraph| (p.start, p.line.clone()))
                .collect(),
            rows,
        });
        if let Some(m) = &self.member {
            let mut state = m.selection.state.borrow_mut();
            if state.group.as_ref() == Some(&m.group) {
                state.pieces.insert(m.piece, laid.clone());
            }
        }
        Drawn {
            laid,
            pieces,
            hitbox,
            segments,
            strokes,
            icons,
        }
    }

    fn paint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Measured,
        drawn: &mut Drawn,
        window: &mut Window,
        cx: &mut App,
    ) {
        let p = Theme::of(window, cx).palette;
        let pointer = window.with_element_state(
            global_id.expect("a selectable text has an id"),
            |s: Option<Rc<Pointer>>, _| {
                let s = s.unwrap_or_default();
                (s.clone(), s)
            },
        );
        let laid = drawn.laid.clone();
        // The selection under the words, as an input draws it.
        if let Some(m) = &self.member
            && let Some(range) = m.selection.selected_in(&m.group, m.piece, laid.text.len())
        {
            let alpha = if m.selection.focus.is_focused(window) {
                0.22
            } else {
                0.12
            };
            for quad in laid.quads(range) {
                window.paint_quad(fill(quad, p.accent.alpha(alpha)));
            }
        }
        let hovered = drawn
            .segments
            .iter()
            .find(|(_, _, h)| h.is_hovered(window))
            .map(|(ix, _, _)| *ix);
        pointer.hovered.set(hovered);
        for (ix, seg, _) in &drawn.segments {
            if hovered == Some(*ix) {
                window.paint_quad(
                    fill(
                        Bounds::new(
                            point(seg.left() - px(2.), seg.top()),
                            size(seg.size.width + px(4.), seg.size.height),
                        ),
                        p.wash_accent(),
                    )
                    .corner_radii(px(radius::SM)),
                );
            }
        }
        for (piece, y) in drawn.pieces.drain(..) {
            let origin = point(laid.bounds.origin.x, y);
            let _ =
                piece.paint_background(origin, laid.line_height, TextAlign::Left, None, window, cx);
            let _ = piece.paint(origin, laid.line_height, TextAlign::Left, None, window, cx);
        }
        for stroke in &drawn.strokes {
            sand::paint_mask(SandMask::Ul, *stroke, p.accent.alpha(0.7), window, cx);
        }
        for (bounds, icon, color) in &drawn.icons {
            let _ = window.paint_svg(
                *bounds,
                icon.shared_path(),
                None,
                TransformationMatrix::unit(),
                *color,
                cx,
            );
        }
        if self.member.is_some() {
            window.set_cursor_style(CursorStyle::IBeam, &drawn.hitbox);
        }
        for (_, _, hit) in &drawn.segments {
            window.set_cursor_style(CursorStyle::PointingHand, hit);
        }
        self.listen(&drawn.hitbox, &drawn.segments, laid, pointer, window);
    }
}

impl SelectableText {
    /// The links' presses, and the selection's press, drag and release.
    fn listen(
        &self,
        hitbox: &Hitbox,
        segments: &[(usize, Bounds<Pixels>, Hitbox)],
        laid: Rc<Laid>,
        pointer: Rc<Pointer>,
        window: &mut Window,
    ) {
        let hits: Rc<Vec<(usize, Hitbox)>> =
            Rc::new(segments.iter().map(|(l, _, h)| (*l, h.clone())).collect());
        let under = move |window: &Window| {
            hits.iter()
                .find(|(_, h)| h.is_hovered(window))
                .map(|(l, _)| *l)
        };
        if !segments.is_empty() {
            let (under, pointer) = (under.clone(), pointer.clone());
            window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, _| {
                if phase == DispatchPhase::Bubble && under(window) != pointer.hovered.get() {
                    window.refresh();
                }
            });
        }
        {
            let (under, pointer) = (under.clone(), pointer.clone());
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble
                    && e.button == MouseButton::Left
                    && let Some(link) = under(window)
                {
                    pointer.pressed.set(Some(link));
                    cx.stop_propagation();
                }
            });
        }
        let opens: Vec<OnLink> = self.links.iter().map(|l| l.open.clone()).collect();
        {
            let (under, pointer) = (under.clone(), pointer.clone());
            window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || e.button != MouseButton::Left {
                    return;
                }
                let Some(pressed) = pointer.pressed.take() else {
                    return;
                };
                if under(window) == Some(pressed)
                    && let Some(open) = opens.get(pressed)
                {
                    cx.stop_propagation();
                    open(window, cx);
                }
            });
        }
        let Some(m) = &self.member else {
            return;
        };
        let (selection, group, piece) = (m.selection.clone(), m.group.clone(), m.piece);
        {
            let (selection, group, hitbox, laid, under) = (
                selection.clone(),
                group.clone(),
                hitbox.clone(),
                laid.clone(),
                under.clone(),
            );
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble
                    || e.button != MouseButton::Left
                    || !hitbox.is_hovered(window)
                    || under(window).is_some()
                {
                    return;
                }
                selection.press(&group, &laid, piece, e);
                selection.focus.focus(window, cx);
                cx.stop_propagation();
                window.refresh();
            });
        }
        {
            let (selection, group) = (selection.clone(), group.clone());
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, _| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let mut state = selection.state.borrow_mut();
                let Some(drag) = state.drag.clone() else {
                    return;
                };
                if drag.owner != piece || state.group.as_ref() != Some(&group) {
                    return;
                }
                if e.pressed_button != Some(MouseButton::Left) {
                    state.drag = None;
                    return;
                }
                let before = (state.anchor, state.head);
                state.drag_to(e.position, &drag.unit);
                if (state.anchor, state.head) != before {
                    window.refresh();
                }
            });
        }
        window.on_mouse_event(move |e: &MouseUpEvent, phase, _, _| {
            if phase != DispatchPhase::Bubble || e.button != MouseButton::Left {
                return;
            }
            let mut state = selection.state.borrow_mut();
            if state.group.as_ref() == Some(&group)
                && state.drag.as_ref().is_some_and(|d| d.owner == piece)
            {
                state.drag = None;
            }
        });
    }
}
