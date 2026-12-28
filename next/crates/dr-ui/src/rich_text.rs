//! Lightweight read-only rich prose for comment cards and panels.
//!
//! Renders multi-paragraph formatted text (soft-wash blockquotes, bullet /
//! ordered / task lists, bold, italic, underline, strike, inline code,
//! highlight washes, web links, and clickable entity links) directly on
//! [`crate::text::shape`] (`prose-linebreak` with [`linebreak::Overflow::Hang`])
//! without mounting a full prose editor.

use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
};

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, CursorStyle, DefiniteLength,
    DispatchPhase, ElementId, FontStyle, GlobalElementId, Hitbox, HitboxBehavior, Hsla,
    InspectorElementId, InteractiveElement as _, IntoElement, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Point, RenderOnce,
    SharedString, StrikethroughStyle, Style, Styled as _, TextAlign, TextRun, UnderlineStyle,
    Window, div, fill, point, prelude::FluentBuilder as _, px, relative, size,
};
use prose_linebreak as linebreak;

use crate::{
    fonts::{self, Role, weight},
    sand::{self, Icon, SandMask},
    style::DrStyled as _,
    text::{Paragraph, shape},
    theme::Theme,
    tokens::{Palette, Rgb, Story, radius, space, surface},
};

/// Callback invoked when the user clicks an entity link or web link.
pub type OnOpen = Rc<dyn Fn(&SharedString, &mut Window, &mut App)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ListKind {
    Bullet,
    Ordered,
    Task,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct BlockStyle {
    pub quote: bool,
    pub list: Option<ListKind>,
    pub list_level: u8,
    pub checked: bool,
    pub indent: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct SpanStyle {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub code: bool,
    /// Highlight color name matching prose highlights (e.g. `"yellow"`,
    /// `"amber"`, `"rose"`, `"sage"`, `"sky"`, `"lavender"`, `""` for the
    /// default highlighter swash, or a `#rgb` / `#rrggbb` hex value).
    pub highlight: Option<SharedString>,
    pub link: Option<SharedString>,
    pub entity: Option<SharedString>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RichSpan {
    pub text: SharedString,
    pub style: SpanStyle,
}

impl RichSpan {
    pub fn plain(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            style: SpanStyle::default(),
        }
    }

    pub fn new(text: impl Into<SharedString>, style: SpanStyle) -> Self {
        Self {
            text: text.into(),
            style,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct RichParagraph {
    pub style: BlockStyle,
    pub spans: Vec<RichSpan>,
}

impl RichParagraph {
    pub fn plain(text: impl Into<SharedString>) -> Self {
        let text = text.into();
        let spans = if text.is_empty() {
            Vec::new()
        } else {
            vec![RichSpan::plain(text)]
        };
        Self {
            style: BlockStyle::default(),
            spans,
        }
    }

    pub fn new(style: BlockStyle, spans: Vec<RichSpan>) -> Self {
        Self { style, spans }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct RichDoc {
    pub paragraphs: Vec<RichParagraph>,
}

impl RichDoc {
    pub fn plain(text: impl Into<SharedString>) -> Self {
        let text = text.into();
        if text.is_empty() {
            return Self {
                paragraphs: Vec::new(),
            };
        }
        let paragraphs = text
            .split('\n')
            .map(|line| {
                let line = line.strip_suffix('\r').unwrap_or(line);
                if line.is_empty() {
                    RichParagraph::default()
                } else {
                    RichParagraph::plain(line.to_owned())
                }
            })
            .collect();
        Self { paragraphs }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum LinkTarget {
    Entity(SharedString),
    Url(SharedString),
}

#[derive(Clone, Debug)]
struct StyledSpan {
    range: Range<usize>,
    style: SpanStyle,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct HighlightRange {
    range: Range<usize>,
    color: SharedString,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct InteractiveRange {
    range: Range<usize>,
    target: LinkTarget,
}

struct NormalizedParagraph {
    text: SharedString,
    spans: Vec<StyledSpan>,
    highlights: Vec<HighlightRange>,
    codes: Vec<Range<usize>>,
    links: Vec<InteractiveRange>,
}

/// Normalizes soft breaks (`\u{2028}`) and CRLF/CR into `\n` so
/// [`crate::text::shape`] breaks lines inside the paragraph while preserving
/// exact byte ranges for every run, background wash, and interactive link.
fn normalize_spans(spans: &[RichSpan]) -> NormalizedParagraph {
    let mut text = String::new();
    let mut styled = Vec::with_capacity(spans.len());
    let mut highlights: Vec<HighlightRange> = Vec::new();
    let mut codes: Vec<Range<usize>> = Vec::new();
    let mut links: Vec<InteractiveRange> = Vec::new();

    for span in spans {
        if span.text.is_empty() {
            continue;
        }
        let start = text.len();
        push_normalized(&mut text, &span.text);
        let end = text.len();
        if start == end {
            continue;
        }
        styled.push(StyledSpan {
            range: start..end,
            style: span.style.clone(),
        });

        if let Some(color) = &span.style.highlight {
            match highlights.last_mut() {
                Some(last) if last.range.end == start && last.color == *color => {
                    last.range.end = end;
                }
                _ => highlights.push(HighlightRange {
                    range: start..end,
                    color: color.clone(),
                }),
            }
        }

        if span.style.code {
            match codes.last_mut() {
                Some(last) if last.end == start => last.end = end,
                _ => codes.push(start..end),
            }
        }

        let target = span
            .style
            .entity
            .as_ref()
            .filter(|id| !id.is_empty())
            .map(|id| LinkTarget::Entity(id.clone()))
            .or_else(|| {
                span.style
                    .link
                    .as_ref()
                    .filter(|url| !url.is_empty())
                    .map(|url| LinkTarget::Url(url.clone()))
            });
        if let Some(target) = target {
            match links.last_mut() {
                Some(last) if last.range.end == start && last.target == target => {
                    last.range.end = end;
                }
                _ => links.push(InteractiveRange {
                    range: start..end,
                    target,
                }),
            }
        }
    }

    NormalizedParagraph {
        text: SharedString::from(text),
        spans: styled,
        highlights,
        codes,
        links,
    }
}

fn push_normalized(out: &mut String, src: &str) {
    let mut chars = src.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{2028}' => out.push('\n'),
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push('\n');
            }
            _ => out.push(c),
        }
    }
}

fn is_safe_web_url(url: &str) -> bool {
    let trimmed = url.trim();
    trimmed
        .get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
        || trimmed
            .get(..7)
            .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
}

fn is_clickable_url(url: &str, has_handler: bool) -> bool {
    !url.is_empty() && (has_handler || is_safe_web_url(url))
}

fn parse_hex_rgb(s: &str) -> Option<Rgb> {
    let hex = s.strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let val = match hex.len() {
        3 => {
            let v = u32::from_str_radix(hex, 16).ok()?;
            let (r, g, b) = ((v >> 8) & 0xf, (v >> 4) & 0xf, v & 0xf);
            (r * 0x11) << 16 | (g * 0x11) << 8 | (b * 0x11)
        }
        6 => u32::from_str_radix(hex, 16).ok()?,
        _ => return None,
    };
    Some(Rgb::hex(val))
}

fn highlight_wash(name: &str, palette: &Palette) -> Hsla {
    let key = name.trim();
    if let Some(rgb) = parse_hex_rgb(key) {
        return rgb.alpha(if palette.dark { 0.36 } else { 0.34 });
    }
    match key.to_ascii_lowercase().as_str() {
        "amber" | "orange" => palette
            .warning
            .alpha(if palette.dark { 0.28 } else { 0.22 }),
        "rose" | "pink" | "red" => {
            if palette.dark {
                Rgb::hsl(350.0, 52.0, 58.0).alpha(0.30)
            } else {
                Rgb::hsl(350.0, 62.0, 66.0).alpha(0.28)
            }
        }
        "sage" | "green" => palette
            .story(Story::S3)
            .alpha(if palette.dark { 0.28 } else { 0.26 }),
        "sky" | "blue" => palette
            .story(Story::S2)
            .alpha(if palette.dark { 0.28 } else { 0.26 }),
        "lavender" | "purple" => {
            palette
                .story(Story::S1)
                .alpha(if palette.dark { 0.28 } else { 0.26 })
        }
        // Default / `""` / `"yellow"`: matches `dr-editor`'s warm highlighter swash.
        _ => {
            if palette.dark {
                Rgb::new(171.0 / 255.0, 133.0 / 255.0, 35.0 / 255.0).alpha(0.42)
            } else {
                Rgb::new(245.0 / 255.0, 196.0 / 255.0, 41.0 / 255.0).alpha(0.38)
            }
        }
    }
}

fn build_runs(
    text_len: usize,
    spans: &[StyledSpan],
    base: &TextRun,
    palette: &Palette,
    has_url_handler: bool,
) -> Vec<TextRun> {
    if spans.is_empty() {
        return vec![TextRun {
            len: text_len,
            ..base.clone()
        }];
    }
    let mut out = Vec::with_capacity(spans.len());
    for span in spans {
        let mut run = TextRun {
            len: span.range.len(),
            background_color: None,
            ..base.clone()
        };
        if span.style.code {
            let w = if span.style.bold {
                weight::SEMIBOLD
            } else {
                weight::REGULAR
            };
            run.font = Role::Code.font(w);
            if span.style.italic {
                run.font.style = FontStyle::Italic;
            }
        } else {
            if span.style.bold {
                run.font.weight = if run.font.family.as_ref() == fonts::SERIF {
                    weight::BOLD
                } else {
                    weight::SEMIBOLD
                };
            }
            if span.style.italic {
                run.font.style = FontStyle::Italic;
            }
        }

        let is_entity = span.style.entity.as_deref().is_some_and(|s| !s.is_empty());
        let is_link = !is_entity
            && span
                .style
                .link
                .as_deref()
                .is_some_and(|url| is_clickable_url(url, has_url_handler));
        if is_entity || is_link {
            run.color = palette.accent.solid();
        }
        if span.style.underline && !is_link && !is_entity {
            run.underline = Some(UnderlineStyle {
                color: Some(run.color),
                thickness: px(1.0),
                wavy: false,
            });
        }
        if span.style.strike {
            run.strikethrough = Some(StrikethroughStyle {
                color: Some(run.color),
                thickness: px(1.0),
            });
        }
        out.push(run);
    }
    out
}

/// Where a text too tall for its place ends ([`WholeRows`]): how far down
/// there is room, and the foot of the last row that is whole above that.
#[derive(Clone, Default)]
pub struct RowCut(Rc<Cell<Cut>>);

#[derive(Clone, Copy, Default)]
struct Cut {
    limit: Pixels,
    last: Pixels,
    /// A row did not fit.
    over: bool,
}

impl RowCut {
    fn row(&self, bottom: Pixels) {
        let mut cut = self.0.get();
        if bottom <= cut.limit + px(0.5) {
            cut.last = cut.last.max(bottom);
        } else {
            cut.over = true;
        }
        self.0.set(cut);
    }
}

/// What holds texts, no taller than `most`: a row that would be cut in two is
/// left out whole. The texts in it are told ([`RichTextView::cut_at`]).
pub struct WholeRows {
    most: Pixels,
    cut: RowCut,
    child: AnyElement,
}

impl WholeRows {
    pub fn new(most: Pixels, cut: RowCut, child: impl IntoElement) -> Self {
        Self {
            most,
            cut,
            child: child.into_any_element(),
        }
    }
}

impl gpui::Element for WholeRows {
    type RequestLayoutState = ();
    type PrepaintState = ();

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
    ) -> (LayoutId, ()) {
        let child = self.child.request_layout(window, cx);
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.max_size.height = self.most.into();
        style.overflow.y = gpui::Overflow::Hidden;
        (window.request_layout(style, [child], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.cut.0.set(Cut {
            limit: bounds.top() + self.most,
            last: bounds.top(),
            over: false,
        });
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.child.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let cut = self.cut.0.get();
        let mut shown = bounds;
        if cut.over && cut.last > bounds.top() {
            shown.size.height = cut.last - bounds.top();
        }
        window.with_content_mask(Some(ContentMask { bounds: shown }), |window| {
            self.child.paint(window, cx);
        });
    }
}

/// Read-only rich-prose paragraph element with Chinese line-breaking rules
/// (`Overflow::Hang`), highlight/inline-code washes, and clickable links.
pub struct RichLine {
    id: ElementId,
    text: SharedString,
    spans: Vec<StyledSpan>,
    highlights: Vec<HighlightRange>,
    codes: Vec<Range<usize>>,
    links: Vec<InteractiveRange>,
    on_open_entity: Option<OnOpen>,
    on_open_url: Option<OnOpen>,
    cut: Option<RowCut>,
}

impl RichLine {
    pub fn new(id: impl Into<ElementId>, spans: &[RichSpan]) -> Self {
        let norm = normalize_spans(spans);
        Self {
            id: id.into(),
            text: norm.text,
            spans: norm.spans,
            highlights: norm.highlights,
            codes: norm.codes,
            links: norm.links,
            on_open_entity: None,
            on_open_url: None,
            cut: None,
        }
    }

    pub fn on_open_entity(
        mut self,
        f: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_entity = Some(Rc::new(f));
        self
    }

    pub fn on_open_url(
        mut self,
        f: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_url = Some(Rc::new(f));
        self
    }

    fn with_handlers(mut self, entity: Option<OnOpen>, url: Option<OnOpen>) -> Self {
        self.on_open_entity = entity;
        self.on_open_url = url;
        self
    }
}

struct ShapedRich {
    wrap: Option<Pixels>,
    font_size: Pixels,
    runs: Vec<TextRun>,
    paragraphs: Vec<Paragraph>,
}

/// Layout state carried from [`gpui::Element::request_layout`] to `prepaint`
/// so paragraphs are not shaped twice in one frame.
pub struct RichLineLayout(Rc<RefCell<Option<ShapedRich>>>);

struct BgQuad {
    bounds: Bounds<Pixels>,
    color: Hsla,
}

enum SegmentKind {
    Entity {
        stroke: Bounds<Pixels>,
    },
    Url {
        origin: Point<Pixels>,
        width: Pixels,
    },
}

struct LinkSegment {
    link_ix: usize,
    kind: SegmentKind,
    hitbox: Option<Hitbox>,
}

pub struct RichRows {
    rows: Vec<(gpui::ShapedLine, Pixels)>,
    highlight_quads: Vec<BgQuad>,
    code_quads: Vec<BgQuad>,
    segments: Vec<LinkSegment>,
    line_height: Pixels,
}

impl RichRows {
    fn empty(line_height: Pixels) -> Self {
        Self {
            rows: Vec::new(),
            highlight_quads: Vec::new(),
            code_quads: Vec::new(),
            segments: Vec::new(),
            line_height,
        }
    }
}

#[derive(Default)]
struct PointerState {
    hovered: Cell<Option<usize>>,
    pressed: Cell<Option<usize>>,
}

/// Where an entity link's sand stroke sits under a row: 7 px high, centred 4 px
/// below the baseline (matches `linked.rs` and `gpui-prose`).
fn stroke_under(x0: Pixels, x1: Pixels, baseline: Pixels) -> Bounds<Pixels> {
    Bounds::new(
        point(x0 - px(1.0), baseline + px(0.5)),
        size(x1 - x0 + px(2.0), px(7.0)),
    )
}

impl gpui::Element for RichLine {
    type RequestLayoutState = RichLineLayout;
    type PrepaintState = RichRows;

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
        cx: &mut App,
    ) -> (LayoutId, RichLineLayout) {
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = window.pixel_snap(window.line_height());
        let palette = Theme::of(window, cx).palette;
        let base = style.to_run(0);
        let runs = build_runs(
            self.text.len(),
            &self.spans,
            &base,
            palette,
            self.on_open_url.is_some(),
        );
        let text = self.text.clone();
        let mut layout_style = Style::default();
        layout_style.size.width = relative(1.0).into();
        let shaped: Rc<RefCell<Option<ShapedRich>>> = Rc::new(RefCell::new(None));
        let last = shaped.clone();
        let id =
            window.request_measured_layout(layout_style, move |known, available, window, _| {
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
                        .fold(px(0.0), |a, b| a.max(b))
                });
                let measured = size(width, line_height * rows.max(1) as f32);
                *last.borrow_mut() = Some(ShapedRich {
                    wrap,
                    font_size,
                    runs: runs.clone(),
                    paragraphs,
                });
                measured
            });
        (id, RichLineLayout(shaped))
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut RichLineLayout,
        window: &mut Window,
        cx: &mut App,
    ) -> RichRows {
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = window.pixel_snap(window.line_height());
        let seen = window.content_mask().bounds;
        if bounds.size.height > px(0.0) && !bounds.intersects(&seen) {
            return RichRows::empty(line_height);
        }
        let palette = Theme::of(window, cx).palette;
        let base = style.to_run(0);
        let runs = build_runs(
            self.text.len(),
            &self.spans,
            &base,
            palette,
            self.on_open_url.is_some(),
        );
        let wrap = Some(bounds.size.width);
        let measured = layout
            .0
            .borrow_mut()
            .take()
            .filter(|s| s.wrap == wrap && s.font_size == font_size && s.runs == runs);
        let paragraphs = match measured {
            Some(s) => s.paragraphs,
            None => shape(
                &self.text,
                &runs,
                font_size,
                wrap,
                linebreak::Overflow::Hang,
                window,
            ),
        };

        let mut rows = Vec::new();
        let mut highlight_quads = Vec::new();
        let mut code_quads = Vec::new();
        let mut segments = Vec::new();
        let mut y = px(0.0);
        let hl_reach = px((f32::from(font_size) * 0.1).min(2.0));
        let code_pad_x = px(1.5);
        let code_wash = palette.desk.solid();

        for para in &paragraphs {
            let mut cursor = para.line.cursor();
            let (ascent, descent) = (para.line.ascent, para.line.descent);
            let content = ascent + descent;

            for (range, x0) in para.breaks.iter() {
                let top = bounds.origin.y + y;
                let left = bounds.origin.x;
                let (row_start, row_end) = (para.start + range.start, para.start + range.end);

                let (box_top, box_bottom, baseline) = if content > px(0.0) {
                    let pad_top = (line_height - content) / 2.0;
                    let baseline = top + pad_top + ascent;
                    let bt = (top + pad_top - px(1.0)).max(top + px(0.5));
                    let bb = (top + pad_top + content + px(1.0))
                        .min(top + line_height - px(0.5))
                        .max(bt);
                    (bt, bb, baseline)
                } else {
                    let bt = top + px(1.0);
                    let bb = (top + line_height - px(1.0)).max(bt);
                    (bt, bb, top + line_height * 0.78)
                };

                let x_span = |r: &Range<usize>| -> Option<(Pixels, Pixels)> {
                    let (a, b) = (r.start.max(row_start), r.end.min(row_end));
                    if a >= b {
                        return None;
                    }
                    let xa = para.line.x_for_index(a - para.start) - *x0;
                    let xb = para.line.x_for_index(b - para.start) - *x0;
                    (xb > xa).then_some((left + xa, left + xb))
                };

                for hl in &self.highlights {
                    if let Some((xa, xb)) = x_span(&hl.range) {
                        let q_left = (xa - hl_reach).max(left);
                        let q_right = (xb + hl_reach).min(xb.max(bounds.right()));
                        highlight_quads.push(BgQuad {
                            bounds: Bounds::from_corners(
                                point(q_left, box_top),
                                point(q_right, box_bottom),
                            ),
                            color: highlight_wash(&hl.color, palette),
                        });
                    }
                }

                for code in &self.codes {
                    if let Some((xa, xb)) = x_span(code) {
                        let q_left = (xa - code_pad_x).max(left);
                        let q_right = (xb + code_pad_x).min(xb.max(bounds.right()));
                        code_quads.push(BgQuad {
                            bounds: Bounds::from_corners(
                                point(q_left, box_top),
                                point(q_right, box_bottom),
                            ),
                            color: code_wash,
                        });
                    }
                }

                for (ix, link) in self.links.iter().enumerate() {
                    if let Some((xa, xb)) = x_span(&link.range) {
                        let (kind, clickable) = match &link.target {
                            LinkTarget::Entity(_) => (
                                SegmentKind::Entity {
                                    stroke: stroke_under(xa, xb, baseline),
                                },
                                self.on_open_entity.is_some(),
                            ),
                            LinkTarget::Url(url) => {
                                if !is_clickable_url(url, self.on_open_url.is_some()) {
                                    continue;
                                }
                                (
                                    SegmentKind::Url {
                                        origin: point(xa, baseline + descent.max(px(2.0)) * 0.45),
                                        width: xb - xa,
                                    },
                                    true,
                                )
                            }
                        };
                        let hitbox = clickable.then(|| {
                            let seg = Bounds::new(point(xa, top), size(xb - xa, line_height));
                            window.insert_hitbox(seg, HitboxBehavior::Normal)
                        });
                        segments.push(LinkSegment {
                            link_ix: ix,
                            kind,
                            hitbox,
                        });
                    }
                }

                rows.push((cursor.take_until(range.end), y));
                y += line_height;
                if let Some(cut) = &self.cut {
                    cut.row(top + line_height);
                }
            }
        }

        RichRows {
            rows,
            highlight_quads,
            code_quads,
            segments,
            line_height,
        }
    }

    fn paint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut RichLineLayout,
        prepaint: &mut RichRows,
        window: &mut Window,
        cx: &mut App,
    ) {
        let p = Theme::of(window, cx).palette;
        let corner = px(radius::SM);
        for q in &prepaint.highlight_quads {
            window.paint_quad(fill(q.bounds, q.color).corner_radii(corner));
        }
        for q in &prepaint.code_quads {
            window.paint_quad(fill(q.bounds, q.color).corner_radii(corner));
        }
        for (piece, y) in prepaint.rows.drain(..) {
            let _ = piece.paint(
                point(bounds.origin.x, bounds.origin.y + y),
                prepaint.line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
        if prepaint.segments.is_empty() {
            return;
        }
        let state = window.with_element_state(
            global_id.expect("a rich paragraph has an id"),
            |s: Option<Rc<PointerState>>, _| {
                let s = s.unwrap_or_default();
                (s.clone(), s)
            },
        );
        let hovered = prepaint
            .segments
            .iter()
            .find(|s| s.hitbox.as_ref().is_some_and(|h| h.is_hovered(window)))
            .map(|s| s.link_ix);
        state.hovered.set(hovered);

        for seg in &prepaint.segments {
            let hot = hovered == Some(seg.link_ix);
            match &seg.kind {
                SegmentKind::Entity { stroke } => {
                    let strength = if hot { 0.95 } else { 0.7 };
                    sand::paint_mask(SandMask::Ul, *stroke, p.accent.alpha(strength), window, cx);
                }
                SegmentKind::Url { origin, width } => {
                    let strength = if hot { 0.95 } else { 0.50 };
                    window.paint_underline(
                        *origin,
                        *width,
                        &UnderlineStyle {
                            color: Some(p.accent.alpha(strength)),
                            thickness: px(1.0),
                            wavy: false,
                        },
                    );
                }
            }
            if let Some(hitbox) = &seg.hitbox {
                window.set_cursor_style(CursorStyle::PointingHand, hitbox);
            }
        }

        let hits: Rc<Vec<(usize, Hitbox)>> = Rc::new(
            prepaint
                .segments
                .iter()
                .filter_map(|s| s.hitbox.as_ref().map(|h| (s.link_ix, h.clone())))
                .collect(),
        );
        if hits.is_empty() {
            return;
        }
        let under = move |window: &Window| {
            hits.iter()
                .find(|(_, h)| h.is_hovered(window))
                .map(|(ix, _)| *ix)
        };
        {
            let (under, state) = (under.clone(), state.clone());
            window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, _| {
                if phase == DispatchPhase::Bubble && under(window) != state.hovered.get() {
                    window.refresh();
                }
            });
        }
        {
            let (under, state) = (under.clone(), state.clone());
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble
                    && e.button == MouseButton::Left
                    && let Some(link) = under(window)
                {
                    state.pressed.set(Some(link));
                    cx.stop_propagation();
                }
            });
        }
        let targets: Vec<LinkTarget> = self.links.iter().map(|l| l.target.clone()).collect();
        let on_open_entity = self.on_open_entity.clone();
        let on_open_url = self.on_open_url.clone();
        window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble || e.button != MouseButton::Left {
                return;
            }
            let Some(pressed) = state.pressed.take() else {
                return;
            };
            if under(window) == Some(pressed) {
                cx.stop_propagation();
                match targets.get(pressed) {
                    Some(LinkTarget::Entity(id)) => {
                        if let Some(open) = &on_open_entity {
                            open(id, window, cx);
                        }
                    }
                    Some(LinkTarget::Url(url)) => {
                        if let Some(open) = &on_open_url {
                            open(url, window, cx);
                        } else if is_safe_web_url(url) {
                            cx.open_url(url.as_ref());
                        }
                    }
                    None => {}
                }
            }
        });
    }
}

/// Computes sequential numbering for [`ListKind::Ordered`] paragraphs,
/// resetting per list run, per nesting level, and across blockquote boundaries.
fn compute_list_numbers(paragraphs: &[RichParagraph]) -> Vec<Option<u32>> {
    let mut counts = [0u32; 9];
    let mut prev_quote = false;
    paragraphs
        .iter()
        .map(|para| {
            let level = usize::from(para.style.list_level.min(8));
            if para.style.quote != prev_quote {
                counts.fill(0);
                prev_quote = para.style.quote;
            }
            match para.style.list {
                Some(ListKind::Ordered) => {
                    for c in &mut counts[level + 1..] {
                        *c = 0;
                    }
                    counts[level] += 1;
                    Some(counts[level])
                }
                Some(ListKind::Bullet | ListKind::Task) => {
                    for c in &mut counts[level..] {
                        *c = 0;
                    }
                    None
                }
                None => {
                    counts.fill(0);
                    None
                }
            }
        })
        .collect()
}

pub fn rich_text(id: impl Into<ElementId>, doc: RichDoc) -> RichTextView {
    RichTextView {
        id: id.into(),
        doc,
        on_open_entity: None,
        on_open_url: None,
        font_role: None,
        font_family: None,
        text_size: None,
        line_height: None,
        paragraph_spacing: None,
        text_color: None,
        cut: None,
    }
}

/// Renders a [`RichDoc`] with multi-paragraph spacing, soft-wash blockquotes
/// (never inset-left vertical bars), bullet/ordered/task lists, and inline
/// rich text. Inherits `window.text_style()` unless explicitly overridden.
#[derive(IntoElement)]
pub struct RichTextView {
    id: ElementId,
    doc: RichDoc,
    on_open_entity: Option<OnOpen>,
    on_open_url: Option<OnOpen>,
    font_role: Option<Role>,
    font_family: Option<SharedString>,
    text_size: Option<Pixels>,
    line_height: Option<DefiniteLength>,
    paragraph_spacing: Option<f32>,
    text_color: Option<Hsla>,
    cut: Option<RowCut>,
}

impl RichTextView {
    /// The text is in a [`WholeRows`] with this cut.
    pub fn cut_at(mut self, cut: &RowCut) -> Self {
        self.cut = Some(cut.clone());
        self
    }

    pub fn on_open_entity(
        mut self,
        f: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_entity = Some(Rc::new(f));
        self
    }

    pub fn on_open_url(
        mut self,
        f: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_url = Some(Rc::new(f));
        self
    }

    pub fn font_role(mut self, role: Role) -> Self {
        self.font_role = Some(role);
        self
    }

    pub fn font_family(mut self, family: impl Into<SharedString>) -> Self {
        self.font_family = Some(family.into());
        self
    }

    pub fn text_size(mut self, size: Pixels) -> Self {
        self.text_size = Some(size);
        self
    }

    pub fn line_height(mut self, line_height: impl Into<DefiniteLength>) -> Self {
        self.line_height = Some(line_height.into());
        self
    }

    pub fn paragraph_spacing(mut self, spacing_em: f32) -> Self {
        self.paragraph_spacing = Some(spacing_em);
        self
    }

    pub fn type_px(mut self, size: f32, line: f32) -> Self {
        self.text_size = Some(px(size));
        self.line_height = Some(px(line).into());
        self
    }

    pub fn text_color(mut self, color: Hsla) -> Self {
        self.text_color = Some(color);
        self
    }
}

enum BlockGroup {
    Single(usize),
    Quote(Range<usize>),
}

impl RenderOnce for RichTextView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let inherited = window.text_style();
        let rem = window.rem_size();
        let font_size = self
            .text_size
            .unwrap_or_else(|| inherited.font_size.to_pixels(rem));
        let line_height_def = self.line_height.unwrap_or(inherited.line_height);
        let raw_line_height = match line_height_def {
            DefiniteLength::Absolute(abs) => abs.to_pixels(rem),
            DefiniteLength::Fraction(frac) => font_size * frac,
        };
        let line_height = window.pixel_snap(raw_line_height);
        let effective_color = self.text_color.unwrap_or(inherited.color);
        let soften_quote_ink = effective_color == p.ink(1).solid();
        let list_ink = p.ink(2).solid();
        let para_gap = self
            .paragraph_spacing
            .map(|em| (f32::from(font_size) * em).round().max(0.0))
            .unwrap_or(space::S2);
        let quote_para_gap = self
            .paragraph_spacing
            .map(|_| para_gap)
            .unwrap_or(space::S1);

        let numbers = compute_list_numbers(&self.doc.paragraphs);
        let mut groups = Vec::new();
        let mut idx = 0;
        while idx < self.doc.paragraphs.len() {
            if self.doc.paragraphs[idx].style.quote {
                let start = idx;
                while idx < self.doc.paragraphs.len() && self.doc.paragraphs[idx].style.quote {
                    idx += 1;
                }
                groups.push(BlockGroup::Quote(start..idx));
            } else {
                groups.push(BlockGroup::Single(idx));
                idx += 1;
            }
        }

        let mut root = div()
            .id(self.id)
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .when_some(self.font_role, |d, role| d.font_role(role))
            .when_some(self.font_family, |d, fam| d.font_family(fam))
            .when_some(self.text_size, |d, size| d.text_size(size))
            .when_some(self.line_height, |d, lh| d.line_height(lh))
            .when_some(self.text_color, |d, color| d.text_color(color));

        let render_para = |i: usize, top_margin: f32| -> AnyElement {
            let para = &self.doc.paragraphs[i];
            let mut line = RichLine::new(("p", i), &para.spans)
                .with_handlers(self.on_open_entity.clone(), self.on_open_url.clone());
            line.cut = self.cut.clone();

            let indent_px = f32::from(para.style.indent.min(8)) * space::S7
                + if para.style.list.is_some() {
                    f32::from(para.style.list_level.min(8)) * space::S7
                } else {
                    0.0
                };

            match para.style.list {
                None => {
                    if top_margin == 0.0 && indent_px == 0.0 {
                        line.into_any_element()
                    } else {
                        div()
                            .w_full()
                            .min_w_0()
                            .when(top_margin > 0.0, |d| d.mt(px(top_margin)))
                            .when(indent_px > 0.0, |d| d.pl(px(indent_px)))
                            .child(line)
                            .into_any_element()
                    }
                }
                Some(kind) => {
                    let marker: AnyElement = match kind {
                        ListKind::Bullet => {
                            let dot = match para.style.list_level % 3 {
                                0 => div().size(px(4.5)).rounded_full().bg(list_ink),
                                1 => div()
                                    .size(px(4.5))
                                    .rounded_full()
                                    .border(px(surface::INDICATOR))
                                    .border_color(list_ink),
                                _ => div().size(px(4.0)).rounded(px(radius::XS)).bg(list_ink),
                            };
                            div()
                                .flex_none()
                                .w(px(16.0))
                                .h(line_height)
                                .mr(px(space::S0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(dot)
                                .into_any_element()
                        }
                        ListKind::Ordered => {
                            let num = numbers[i].unwrap_or(1);
                            div()
                                .flex_none()
                                .min_w(px(18.0))
                                .h(line_height)
                                .pr(px(space::S1))
                                .flex()
                                .items_center()
                                .justify_end()
                                .tabular_nums()
                                .text_color(list_ink)
                                .child(format!("{num}."))
                                .into_any_element()
                        }
                        ListKind::Task => {
                            let icon_size = (f32::from(font_size) * 0.92).clamp(11.0, 18.0);
                            let (icon_kind, icon_color) = if para.style.checked {
                                (Icon::TaskDone, p.accent.solid())
                            } else {
                                (Icon::TaskTodo, p.rule_strong.solid())
                            };
                            div()
                                .flex_none()
                                .w(px(18.0))
                                .h(line_height)
                                .mr(px(space::S1))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(sand::icon(icon_kind, icon_size, icon_color))
                                .into_any_element()
                        }
                    };

                    let text_col = div()
                        .flex_1()
                        .min_w_0()
                        .when(kind == ListKind::Task && para.style.checked, |d| {
                            d.text_color(p.muted().solid()).line_through()
                        })
                        .child(line);

                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .items_start()
                        .when(top_margin > 0.0, |d| d.mt(px(top_margin)))
                        .when(indent_px > 0.0, |d| d.pl(px(indent_px)))
                        .child(marker)
                        .child(text_col)
                        .into_any_element()
                }
            }
        };

        for (group_ix, group) in groups.iter().enumerate() {
            let group_margin = if group_ix == 0 {
                0.0
            } else {
                match (&groups[group_ix - 1], group) {
                    (BlockGroup::Single(prev), BlockGroup::Single(cur))
                        if self.doc.paragraphs[*prev].style.list.is_some()
                            && self.doc.paragraphs[*cur].style.list.is_some() =>
                    {
                        space::S0
                    }
                    _ => para_gap,
                }
            };

            match group {
                BlockGroup::Single(i) => {
                    root = root.child(render_para(*i, group_margin));
                }
                BlockGroup::Quote(range) => {
                    let mut quote_box = div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .when(group_margin > 0.0, |d| d.mt(px(group_margin)))
                        .bg(p.desk.alpha(if p.dark { 0.7 } else { 0.5 }))
                        .rounded(px(radius::MD))
                        .px(px(space::S3))
                        .py(px(space::S2))
                        .when(soften_quote_ink, |d| d.text_color(p.ink(2).solid()));

                    for i in range.clone() {
                        let inner_margin = if i == range.start {
                            0.0
                        } else if self.doc.paragraphs[i - 1].style.list.is_some()
                            && self.doc.paragraphs[i].style.list.is_some()
                        {
                            space::S0
                        } else {
                            quote_para_gap
                        };
                        quote_box = quote_box.child(render_para(i, inner_margin));
                    }
                    root = root.child(quote_box);
                }
            }
        }

        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ordered(level: u8) -> RichParagraph {
        RichParagraph::new(
            BlockStyle {
                list: Some(ListKind::Ordered),
                list_level: level,
                ..BlockStyle::default()
            },
            vec![RichSpan::plain("item")],
        )
    }

    fn bullet(level: u8) -> RichParagraph {
        RichParagraph::new(
            BlockStyle {
                list: Some(ListKind::Bullet),
                list_level: level,
                ..BlockStyle::default()
            },
            vec![RichSpan::plain("item")],
        )
    }

    #[test]
    fn plain_doc_splits_paragraphs_and_handles_empty_and_crlf() {
        assert!(RichDoc::plain("").paragraphs.is_empty());

        let doc = RichDoc::plain("第一段\r\n\r\n第二段\n第三段");
        assert_eq!(doc.paragraphs.len(), 4);
        assert_eq!(doc.paragraphs[0].spans[0].text.as_ref(), "第一段");
        assert!(doc.paragraphs[1].spans.is_empty());
        assert_eq!(doc.paragraphs[2].spans[0].text.as_ref(), "第二段");
        assert_eq!(doc.paragraphs[3].spans[0].text.as_ref(), "第三段");
    }

    #[test]
    fn normalize_replaces_soft_breaks_and_merges_contiguous_ranges() {
        let norm = normalize_spans(&[
            RichSpan::new(
                "阿",
                SpanStyle {
                    bold: true,
                    highlight: Some("yellow".into()),
                    entity: Some("e-aq".into()),
                    ..SpanStyle::default()
                },
            ),
            RichSpan::new(
                "Q\u{2028}续",
                SpanStyle {
                    italic: true,
                    highlight: Some("yellow".into()),
                    entity: Some("e-aq".into()),
                    ..SpanStyle::default()
                },
            ),
            RichSpan::new(
                "code",
                SpanStyle {
                    code: true,
                    ..SpanStyle::default()
                },
            ),
            RichSpan::new(
                "!",
                SpanStyle {
                    code: true,
                    bold: true,
                    ..SpanStyle::default()
                },
            ),
        ]);

        assert_eq!(norm.text.as_ref(), "阿Q\n续code!");
        let aq_len = "阿Q\n续".len();
        assert_eq!(
            norm.highlights,
            vec![HighlightRange {
                range: 0..aq_len,
                color: "yellow".into()
            }]
        );
        assert_eq!(
            norm.links,
            vec![InteractiveRange {
                range: 0..aq_len,
                target: LinkTarget::Entity("e-aq".into())
            }]
        );
        assert_eq!(norm.codes, vec![aq_len..norm.text.len()]);
    }

    #[test]
    fn ordered_list_numbers_reset_per_run_level_and_quote_boundary() {
        let mut quoted_ordered = ordered(0);
        quoted_ordered.style.quote = true;
        let paragraphs = vec![
            ordered(0),
            ordered(1),
            ordered(1),
            ordered(0),
            bullet(1),
            ordered(0),
            bullet(0),
            ordered(0),
            RichParagraph::plain("break"),
            ordered(0),
            quoted_ordered,
        ];
        assert_eq!(
            compute_list_numbers(&paragraphs),
            vec![
                Some(1),
                Some(1),
                Some(2),
                Some(2),
                None,
                Some(3),
                None,
                Some(1),
                None,
                Some(1),
                Some(1),
            ]
        );
    }

    #[test]
    fn safe_web_url_allows_only_http_and_https() {
        assert!(is_safe_web_url("https://example.com/a"));
        assert!(is_safe_web_url("HTTP://example.com"));
        assert!(!is_safe_web_url("javascript:alert(1)"));
        assert!(!is_safe_web_url("file:///etc/passwd"));
        assert!(!is_safe_web_url("中文路径"));
        assert!(!is_safe_web_url(""));
    }

    #[test]
    fn highlight_wash_handles_named_hex_and_fallback_in_light_and_dark() {
        for palette in [&Palette::LIGHT, &Palette::DARK] {
            for name in [
                "",
                "yellow",
                "amber",
                "rose",
                "sage",
                "sky",
                "lavender",
                "#fef08a",
                "unknown-color",
            ] {
                let wash = highlight_wash(name, palette);
                assert!(
                    wash.a > 0.15 && wash.a < 0.6,
                    "{name}: unexpected alpha {}",
                    wash.a
                );
            }
            assert_ne!(
                highlight_wash("sage", palette),
                highlight_wash("sky", palette)
            );
        }
    }

    #[test]
    fn build_runs_covers_text_and_applies_styles_and_inherited_strike() {
        let norm = normalize_spans(&[
            RichSpan::plain("普通"),
            RichSpan::new(
                "粗斜",
                SpanStyle {
                    bold: true,
                    italic: true,
                    underline: true,
                    ..SpanStyle::default()
                },
            ),
            RichSpan::new(
                "code",
                SpanStyle {
                    code: true,
                    ..SpanStyle::default()
                },
            ),
            RichSpan::new(
                "阿Q",
                SpanStyle {
                    entity: Some("aq".into()),
                    strike: true,
                    ..SpanStyle::default()
                },
            ),
        ]);
        let base = TextRun {
            len: 0,
            font: Role::Ui.font(weight::REGULAR),
            color: Palette::LIGHT.ink(1).solid(),
            background_color: None,
            underline: None,
            strikethrough: Some(StrikethroughStyle {
                color: None,
                thickness: px(1.0),
            }),
        };
        let runs = build_runs(norm.text.len(), &norm.spans, &base, &Palette::LIGHT, false);
        let total_len: usize = runs.iter().map(|r| r.len).sum();
        assert_eq!(total_len, norm.text.len());
        assert_eq!(runs[0].font.weight, weight::REGULAR);
        assert!(runs[0].strikethrough.is_some(), "inherited strike kept");
        assert_eq!(runs[1].font.weight, weight::SEMIBOLD);
        assert_eq!(runs[1].font.style, FontStyle::Italic);
        assert!(runs[1].underline.is_some());
        assert_eq!(runs[2].font.family.as_ref(), fonts::MONO);
        assert_eq!(runs[3].color, Palette::LIGHT.accent.solid());
        assert!(runs[3].strikethrough.is_some());

        let serif_base = TextRun {
            font: Role::Prose.font(weight::REGULAR),
            ..base
        };
        let serif_runs = build_runs(
            norm.text.len(),
            &norm.spans,
            &serif_base,
            &Palette::LIGHT,
            false,
        );
        assert_eq!(serif_runs[1].font.weight, weight::BOLD);

        let mut custom_font = Role::Prose.font(weight::REGULAR);
        custom_font.family = SharedString::from("PingFang SC");
        let custom_base = TextRun {
            font: custom_font,
            ..serif_base
        };
        let custom_runs = build_runs(
            norm.text.len(),
            &norm.spans,
            &custom_base,
            &Palette::LIGHT,
            false,
        );
        assert_eq!(custom_runs[0].font.family.as_ref(), "PingFang SC");
        assert_eq!(custom_runs[1].font.family.as_ref(), "PingFang SC");
        assert_eq!(custom_runs[1].font.weight, weight::SEMIBOLD);
        assert_eq!(custom_runs[2].font.family.as_ref(), fonts::MONO);
    }

    #[test]
    fn parse_hex_rgb_expands_three_digit_and_rejects_invalid() {
        assert_eq!(parse_hex_rgb("#ff0"), parse_hex_rgb("#ffff00"));
        assert_eq!(parse_hex_rgb("#f88"), parse_hex_rgb("#ff8888"));
        assert_eq!(parse_hex_rgb("#0af"), parse_hex_rgb("#00aaff"));
        assert_eq!(parse_hex_rgb("#0AF"), parse_hex_rgb("#00aaff"));
        assert_eq!(parse_hex_rgb("#f88"), Some(Rgb::hex(0xff8888)));
        assert_eq!(parse_hex_rgb("#0af"), Some(Rgb::hex(0x00aaff)));

        for invalid in ["", "#ff", "#ffff", "#1234567", "ff0", "#+12", "#ggg"] {
            assert_eq!(parse_hex_rgb(invalid), None, "expected None for {invalid}");
        }

        for palette in [&Palette::LIGHT, &Palette::DARK] {
            assert_eq!(
                highlight_wash("#f88", palette),
                highlight_wash("#ff8888", palette)
            );
            assert_eq!(
                highlight_wash("#0af", palette),
                highlight_wash("#00aaff", palette)
            );
        }
    }

    #[test]
    fn build_runs_gates_unsafe_url_styling_and_suppresses_double_underline() {
        let norm = normalize_spans(&[
            RichSpan::new(
                "unsafe",
                SpanStyle {
                    link: Some("javascript:alert(1)".into()),
                    ..SpanStyle::default()
                },
            ),
            RichSpan::new(
                "unsafe-ul",
                SpanStyle {
                    link: Some("javascript:alert(1)".into()),
                    underline: true,
                    ..SpanStyle::default()
                },
            ),
            RichSpan::new(
                "safe-ul",
                SpanStyle {
                    link: Some("https://example.com".into()),
                    underline: true,
                    ..SpanStyle::default()
                },
            ),
            RichSpan::new(
                "entity-ul",
                SpanStyle {
                    entity: Some("entry-aq".into()),
                    underline: true,
                    ..SpanStyle::default()
                },
            ),
        ]);
        let base = TextRun {
            len: 0,
            font: Role::Ui.font(weight::REGULAR),
            color: Palette::LIGHT.ink(1).solid(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let accent = Palette::LIGHT.accent.solid();

        let no_handler = build_runs(norm.text.len(), &norm.spans, &base, &Palette::LIGHT, false);
        assert_eq!(no_handler[0].color, base.color);
        assert!(no_handler[0].underline.is_none());
        assert_eq!(no_handler[1].color, base.color);
        assert!(no_handler[1].underline.is_some());
        assert_eq!(no_handler[2].color, accent);
        assert!(no_handler[2].underline.is_none());
        assert_eq!(no_handler[3].color, accent);
        assert!(no_handler[3].underline.is_none());

        let with_handler = build_runs(norm.text.len(), &norm.spans, &base, &Palette::LIGHT, true);
        assert_eq!(with_handler[0].color, accent);
        assert_eq!(with_handler[1].color, accent);
        assert!(with_handler[1].underline.is_none());
        assert_eq!(with_handler[3].color, accent);
        assert!(with_handler[3].underline.is_none());
    }

    /// A row that does not fit is left out whole, wherever the rows of the
    /// paragraphs before it end (X-jny-12: the last row was cut in two).
    #[gpui::test]
    fn a_text_too_tall_for_its_place_ends_with_a_whole_row(cx: &mut gpui::TestAppContext) {
        let window = cx.add_empty_window();
        let mut seen = |most: f32| {
            let cut = RowCut::default();
            let text = rich_text("t", RichDoc::plain("一\n二\n三\n四"))
                .text_size(px(10.0))
                .line_height(px(20.0))
                .paragraph_spacing(0.5)
                .cut_at(&cut);
            let child = div().flex_none().w_full().child(text);
            window.draw(
                point(px(0.0), px(0.0)),
                size(px(200.0), px(400.0)),
                |_, _| WholeRows::new(px(most), cut.clone(), child),
            );
            let cut = cut.0.get();
            if cut.over { f32::from(cut.last) } else { most }
        };
        // Rows end at 20, 45, 70 and 95.
        assert_eq!(seen(60.0), 45.0);
        assert_eq!(seen(70.0), 70.0);
        assert_eq!(seen(94.0), 70.0);
        assert_eq!(seen(95.0), 95.0);
        assert_eq!(seen(300.0), 300.0, "all of it");
    }
}
