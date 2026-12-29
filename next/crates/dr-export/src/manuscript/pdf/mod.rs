//! A5 PDF typeset in Rust: installed fonts embedded as subsets, CJK
//! punctuation spacing and justification, a contents page with page numbers,
//! bookmarks and document metadata.
mod fonts;
mod layout;

use std::num::NonZeroU32;
use std::ops::Range;
use std::rc::Rc;

use fontdb::Database;
use krilla::Document;
use krilla::action::{Action, LinkAction};
use krilla::annotation::{Annotation, LinkAnnotation, Target};
use krilla::color::rgb;
use krilla::destination::XyzDestination;
use krilla::geom::{PathBuilder, Point, Rect, Size, Transform};
use krilla::image::Image;
use krilla::metadata::{DateTime, Metadata};
use krilla::outline::{Outline, OutlineNode};
use krilla::page::{NumberingStyle, PageLabel, PageSettings};
use krilla::paint::{Fill, LineCap, LineJoin, Stroke, StrokeDash};
use krilla::text::{GlyphId, KrillaGlyph};

use fonts::FontSet;
pub(crate) use fonts::system_fonts;
use layout::{
    FontRun, Line, Shaped, Shaper, TextStyle, begins_at_the_right, break_lines, distribute,
    font_runs, in_reading_order,
};

use super::text::Language;
use super::{Align, Block, Book, ListKind, Run, Section};

/// A5 in points.
const PAGE_W: f32 = 419.53;
const PAGE_H: f32 = 595.28;
const TOP: f32 = 56.0;
const FOOTER_BASELINE: f32 = PAGE_H - 34.0;

/// Measures that depend on the book's script.
struct Metrics {
    body: f32,
    leading: f32,
    width: f32,
    left: f32,
    bottom: f32,
}

impl Metrics {
    fn new(cjk: bool) -> Self {
        let body = if cjk { 10.5 } else { 11.0 };
        let leading = body * if cjk { 1.75 } else { 1.42 };
        // A CJK measure is a whole number of characters.
        let width = if cjk { body * 30.0 } else { 312.0 };
        let lines = ((PAGE_H - TOP - 60.0) / leading).floor();
        Self {
            body,
            leading,
            width,
            left: (PAGE_W - width) / 2.0,
            bottom: TOP + lines * leading,
        }
    }

    fn em(&self) -> f32 {
        self.body
    }
}

/// One paragraph to typeset.
struct Para {
    text: String,
    spans: Vec<(Range<usize>, usize)>,
    runs: Vec<FontRun>,
    size: f32,
    line_height: f32,
    align: Align,
    first_indent: f32,
    left: f32,
    right: f32,
    shade: Option<[u8; 3]>,
}

impl Para {
    /// The same box without text, for drawing pre-shaped lines.
    fn geometry(&self) -> Para {
        Para {
            text: String::new(),
            spans: Vec::new(),
            runs: Vec::new(),
            size: self.size,
            line_height: self.line_height,
            align: self.align,
            first_indent: self.first_indent,
            left: self.left,
            right: self.right,
            shade: self.shade,
        }
    }
}

/// The body as a vertical flow; pagination happens after shaping.
enum Flow {
    /// Start a page unless the current one is empty.
    NewPage,
    /// An act title alone on its page.
    Part { para: usize, anchor: usize },
    /// A chapter opening; the anchor is the chapter's bookmark.
    Chapter { anchor: usize },
    /// Vertical space, dropped at the top of a page.
    Space(f32),
    /// An empty editor paragraph: one blank line.
    Blank(f32),
    Para {
        para: usize,
        /// Lines of the next paragraph that must share this page.
        keep: usize,
        space_after: f32,
    },
    Table {
        cells: Vec<Vec<usize>>,
        left: f32,
        right: f32,
    },
    Image {
        index: usize,
        w: f32,
        h: f32,
        left: f32,
        right: f32,
        caption: Option<usize>,
    },
}

struct Anchor {
    title: String,
    act: bool,
    depth: Option<u8>,
    toc_para: Option<usize>,
    page: usize,
    y: f32,
}

enum LinkTarget {
    Uri(String),
    Body { page: usize, y: f32 },
}

enum Op {
    Glyphs {
        x: f32,
        y: f32,
        face: usize,
        size: f32,
        glyphs: Vec<KrillaGlyph>,
        text: Rc<str>,
    },
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: Option<[u8; 3]>,
    },
    Dots {
        x1: f32,
        x2: f32,
        y: f32,
    },
    Cover {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    },
    Image {
        index: usize,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    },
}

#[derive(Default)]
struct PageOps {
    ops: Vec<Op>,
    links: Vec<(Rect, LinkTarget)>,
}

struct Builder<'a> {
    book: &'a Book<'a>,
    metrics: Metrics,
    cjk: bool,
    styles: Vec<TextStyle>,
    paras: Vec<Para>,
    flow: Vec<Flow>,
    anchors: Vec<Anchor>,
    image_index: usize,
}

impl Builder<'_> {
    fn style(&mut self, style: TextStyle) -> usize {
        if let Some(index) = self.styles.iter().position(|known| known == &style) {
            return index;
        }
        self.styles.push(style);
        self.styles.len() - 1
    }

    fn para_from_runs(&mut self, runs: &[Run], size: f32, bold: bool) -> Para {
        let mut text = String::new();
        let mut spans = Vec::new();
        for run in runs {
            let piece = run.text.replace('\t', " ");
            if piece.is_empty() {
                continue;
            }
            let style = self.style(TextStyle {
                size,
                bold: bold || run.bold,
                italic: run.italic,
                underline: run.underline,
                strike: run.strike,
                code: run.code,
                highlight: run.highlight,
                href: run.href.as_ref().map(|href| href.trim().to_string()),
            });
            let start = text.len();
            text.push_str(&piece);
            spans.push((start..text.len(), style));
        }
        Para {
            text,
            spans,
            runs: Vec::new(),
            size,
            line_height: size * if self.cjk { 1.75 } else { 1.42 },
            align: Align::Justify,
            first_indent: 0.0,
            left: 0.0,
            right: 0.0,
            shade: None,
        }
    }

    fn plain_para(
        &mut self,
        text: &str,
        style: TextStyle,
        align: Align,
        line_height: f32,
    ) -> usize {
        let size = style.size;
        let style = self.style(style);
        self.paras.push(Para {
            text: text.to_string(),
            spans: vec![(0..text.len(), style)],
            runs: Vec::new(),
            size,
            line_height,
            align,
            first_indent: 0.0,
            left: 0.0,
            right: 0.0,
            shade: None,
        });
        self.paras.len() - 1
    }

    fn blocks(&mut self, blocks: &[Block], quote: f32, shade: Option<[u8; 3]>, first: &mut bool) {
        let em = self.metrics.em();
        let leading = self.metrics.leading;
        for block in blocks {
            match block {
                Block::Heading { level, runs, align } => {
                    // H1–H3 step down in size; alignment is the author's.
                    let (size, before, after) = match level {
                        1 => (if self.cjk { 12.0 } else { 12.5 }, 1.0, 0.5),
                        2 => (11.0, 0.75, 0.25),
                        _ => (self.metrics.body, 0.5, 0.25),
                    };
                    let mut para = self.para_from_runs(runs, size, true);
                    para.align = if *align == Align::Justify {
                        Align::Left
                    } else {
                        *align
                    };
                    para.line_height = size * 1.5;
                    para.left = quote;
                    para.right = quote;
                    para.shade = shade;
                    self.paras.push(para);
                    self.flow.push(Flow::Space(before * leading));
                    self.flow.push(Flow::Para {
                        para: self.paras.len() - 1,
                        keep: 2,
                        space_after: after * leading,
                    });
                    self.flow.push(Flow::Space(after * leading));
                    *first = true;
                }
                Block::Paragraph {
                    runs,
                    align,
                    indent,
                } => {
                    if runs.iter().all(|run| run.text.is_empty()) {
                        self.flow.push(Flow::Blank(leading));
                        continue;
                    }
                    let mut para = self.para_from_runs(runs, self.metrics.body, false);
                    para.align = *align;
                    para.line_height = leading;
                    para.left = quote + f32::from(*indent) * 2.0 * em;
                    para.right = quote;
                    para.shade = shade;
                    para.first_indent = if shade.is_some() {
                        0.0
                    } else {
                        match align {
                            Align::Center | Align::Right => 0.0,
                            _ if self.cjk => 2.0 * em,
                            _ if *first => 0.0,
                            _ => 1.5 * em,
                        }
                    };
                    self.paras.push(para);
                    self.flow.push(Flow::Para {
                        para: self.paras.len() - 1,
                        keep: 0,
                        space_after: 0.0,
                    });
                    *first = false;
                }
                Block::List { kind, items } => {
                    self.flow.push(Flow::Space(0.3 * leading));
                    let mut counters = [0usize; 9];
                    for item in items {
                        let lvl = usize::from(item.level.min(8));
                        for c in &mut counters[lvl + 1..] {
                            *c = 0;
                        }
                        let prefix = match kind {
                            ListKind::Bullet => "• ".to_string(),
                            ListKind::Ordered => {
                                counters[lvl] += 1;
                                format!("{}. ", counters[lvl])
                            }
                            ListKind::Task => {
                                if item.checked {
                                    "☑ ".to_string()
                                } else {
                                    "☐ ".to_string()
                                }
                            }
                        };
                        let mut item_runs = Vec::with_capacity(item.runs.len() + 1);
                        item_runs.push(Run {
                            text: prefix,
                            ..Run::default()
                        });
                        item_runs.extend(item.runs.iter().cloned());
                        let mut para = self.para_from_runs(&item_runs, self.metrics.body, false);
                        para.align = Align::Left;
                        para.line_height = leading;
                        para.first_indent = 0.0;
                        para.left = quote + (1.2 + f32::from(item.level.min(8)) * 1.5) * em;
                        para.right = quote;
                        para.shade = shade;
                        self.paras.push(para);
                        self.flow.push(Flow::Para {
                            para: self.paras.len() - 1,
                            keep: 0,
                            space_after: 0.0,
                        });
                    }
                    self.flow.push(Flow::Space(0.3 * leading));
                    *first = true;
                }
                Block::CodeBlock { text, .. } => {
                    let code_size = self.metrics.body * 0.9;
                    let code_leading = self.metrics.leading * 0.92;
                    let expanded = text.replace('\t', "    ");
                    let style = self.style(TextStyle {
                        code: true,
                        ..TextStyle::plain(code_size)
                    });
                    let spans = if expanded.is_empty() {
                        Vec::new()
                    } else {
                        vec![(0..expanded.len(), style)]
                    };
                    self.paras.push(Para {
                        text: expanded,
                        spans,
                        runs: Vec::new(),
                        size: code_size,
                        line_height: code_leading,
                        align: Align::Left,
                        first_indent: 0.0,
                        left: quote + 0.9 * em,
                        right: quote + 0.9 * em,
                        shade: Some([245, 245, 244]),
                    });
                    self.flow.push(Flow::Space(0.4 * leading));
                    self.flow.push(Flow::Para {
                        para: self.paras.len() - 1,
                        keep: 0,
                        space_after: 0.0,
                    });
                    self.flow.push(Flow::Space(0.4 * leading));
                    *first = true;
                }
                Block::Callout { blocks, .. } => {
                    self.flow.push(Flow::Space(0.4 * leading));
                    let mut inner = true;
                    self.blocks(blocks, quote + 1.2 * em, Some([245, 245, 244]), &mut inner);
                    self.flow.push(Flow::Space(0.4 * leading));
                    *first = true;
                }
                Block::Table { rows, header } => {
                    let cell_size = self.metrics.body * 0.95;
                    let cell_leading = cell_size * if self.cjk { 1.6 } else { 1.4 };
                    let cells: Vec<Vec<usize>> = rows
                        .iter()
                        .enumerate()
                        .map(|(ix, row)| {
                            // The header row's words bold.
                            let head = *header && ix == 0;
                            row.iter()
                                .map(|cell| {
                                    let mut para = self.para_from_runs(cell, cell_size, head);
                                    para.align = Align::Left;
                                    para.line_height = cell_leading;
                                    para.first_indent = 0.0;
                                    self.paras.push(para);
                                    self.paras.len() - 1
                                })
                                .collect()
                        })
                        .collect();
                    self.flow.push(Flow::Space(0.4 * leading));
                    self.flow.push(Flow::Table {
                        cells,
                        left: quote,
                        right: quote,
                    });
                    self.flow.push(Flow::Space(0.4 * leading));
                    *first = true;
                }
                Block::Quote { blocks } => {
                    self.flow.push(Flow::Space(0.4 * leading));
                    let mut inner = true;
                    self.blocks(blocks, quote + 2.0 * em, shade, &mut inner);
                    self.flow.push(Flow::Space(0.4 * leading));
                    *first = true;
                }
                Block::Image { caption, .. } => {
                    let index = self.image_index;
                    self.image_index += 1;
                    if let Some(img) = self.book.images.get(index) {
                        let avail_w = (self.metrics.width - 2.0 * quote).max(36.0);
                        let max_h = ((self.metrics.bottom - TOP) * 0.72).max(72.0);
                        let nat_w = img.width.max(1) as f32 * 0.75;
                        let nat_h = img.height.max(1) as f32 * 0.75;
                        let scale = 1.0_f32.min(avail_w / nat_w).min(max_h / nat_h);
                        let w = (nat_w * scale).max(1.0);
                        let h = (nat_h * scale).max(1.0);
                        let trimmed = caption.trim();
                        let caption_para = (!trimmed.is_empty()).then(|| {
                            let cap_size = (self.metrics.body - 1.0).max(8.5);
                            let cap_leading = cap_size * if self.cjk { 1.6 } else { 1.4 };
                            let p = self.plain_para(
                                trimmed,
                                TextStyle::plain(cap_size),
                                Align::Center,
                                cap_leading,
                            );
                            self.paras[p].left = quote;
                            self.paras[p].right = quote;
                            self.paras[p].shade = shade;
                            p
                        });
                        self.flow.push(Flow::Space(0.5 * leading));
                        self.flow.push(Flow::Image {
                            index,
                            w,
                            h,
                            left: quote,
                            right: quote,
                            caption: caption_para,
                        });
                        self.flow.push(Flow::Space(0.5 * leading));
                    }
                    *first = true;
                }
                Block::Break => {
                    let para = self.plain_para(
                        "*    *    *",
                        TextStyle::plain(self.metrics.body),
                        Align::Center,
                        leading,
                    );
                    self.flow.push(Flow::Space(0.5 * leading));
                    self.flow.push(Flow::Para {
                        para,
                        keep: 1,
                        space_after: 0.5 * leading,
                    });
                    self.flow.push(Flow::Space(0.5 * leading));
                    *first = true;
                }
            }
        }
    }

    fn build_body(&mut self, with_toc: bool) {
        let sections = self.book.sections();
        let has_acts = self.book.has_acts();
        let toc_size = self.metrics.body;
        for section in sections {
            match section {
                Section::Act { title } => {
                    let size = if self.cjk { 20.0 } else { 22.0 };
                    let para =
                        self.plain_para(title, TextStyle::bold(size), Align::Center, size * 1.5);
                    let toc_para = with_toc.then(|| {
                        self.plain_para(
                            title,
                            TextStyle::bold(toc_size),
                            Align::Left,
                            toc_size * 1.6,
                        )
                    });
                    self.anchors.push(Anchor {
                        title: title.clone(),
                        act: true,
                        depth: None,
                        toc_para,
                        page: 0,
                        y: 0.0,
                    });
                    self.flow.push(Flow::NewPage);
                    self.flow.push(Flow::Part {
                        para,
                        anchor: self.anchors.len() - 1,
                    });
                }
                Section::Chapter {
                    title,
                    show_title,
                    depth,
                    blocks,
                } => {
                    let toc_para = with_toc.then(|| {
                        let style = match depth {
                            Some(0) => TextStyle::bold(toc_size),
                            _ => TextStyle::plain(toc_size),
                        };
                        let para = self.plain_para(title, style, Align::Left, toc_size * 1.6);
                        match depth {
                            Some(d) => {
                                self.paras[para].left = f32::from((*d).min(6)) * 1.5 * toc_size;
                            }
                            None if has_acts => {
                                self.paras[para].left = 2.0 * toc_size;
                            }
                            None => {}
                        }
                        para
                    });
                    self.anchors.push(Anchor {
                        title: title.clone(),
                        act: false,
                        depth: *depth,
                        toc_para,
                        page: 0,
                        y: 0.0,
                    });
                    match depth {
                        Some(d) if *d > 0 => {
                            self.flow.push(Flow::Space(1.6 * self.metrics.leading));
                        }
                        _ => self.flow.push(Flow::NewPage),
                    }
                    self.flow.push(Flow::Chapter {
                        anchor: self.anchors.len() - 1,
                    });
                    if *show_title {
                        match depth {
                            Some(d) => {
                                let (size, before_mul, after_mul, align) = match d {
                                    0 => (
                                        if self.cjk { 20.0 } else { 22.0 },
                                        2.5,
                                        1.6,
                                        Align::Center,
                                    ),
                                    1 => {
                                        (if self.cjk { 17.0 } else { 19.0 }, 1.6, 1.0, Align::Left)
                                    }
                                    2 => {
                                        (if self.cjk { 15.0 } else { 16.5 }, 1.3, 0.8, Align::Left)
                                    }
                                    3 => {
                                        (if self.cjk { 13.5 } else { 15.0 }, 1.1, 0.6, Align::Left)
                                    }
                                    _ => {
                                        (if self.cjk { 12.8 } else { 13.5 }, 0.9, 0.5, Align::Left)
                                    }
                                };
                                let para = self.plain_para(
                                    title,
                                    TextStyle::bold(size),
                                    align,
                                    size * 1.5,
                                );
                                self.flow
                                    .push(Flow::Space(before_mul * self.metrics.leading));
                                self.flow.push(Flow::Para {
                                    para,
                                    keep: 2,
                                    space_after: after_mul * self.metrics.leading,
                                });
                                self.flow
                                    .push(Flow::Space(after_mul * self.metrics.leading));
                            }
                            None => {
                                let size = if self.cjk { 16.0 } else { 18.0 };
                                let para = self.plain_para(
                                    title,
                                    TextStyle::bold(size),
                                    Align::Center,
                                    size * 1.5,
                                );
                                self.flow.push(Flow::Space(3.0 * self.metrics.leading));
                                self.flow.push(Flow::Para {
                                    para,
                                    keep: 2,
                                    space_after: 2.0 * self.metrics.leading,
                                });
                                self.flow.push(Flow::Space(2.0 * self.metrics.leading));
                            }
                        }
                    }
                    let mut first = true;
                    self.blocks(blocks, 0.0, None, &mut first);
                }
            }
        }
    }
}

/// Places shaped paragraphs onto pages.
struct Pager<'s> {
    metrics: &'s Metrics,
    fonts: &'s FontSet,
    styles: &'s [TextStyle],
    pages: Vec<PageOps>,
    page: PageOps,
    y: f32,
}

impl<'s> Pager<'s> {
    fn new(metrics: &'s Metrics, fonts: &'s FontSet, styles: &'s [TextStyle]) -> Self {
        Self {
            metrics,
            fonts,
            styles,
            pages: Vec::new(),
            page: PageOps::default(),
            y: TOP,
        }
    }

    fn at_top(&self) -> bool {
        self.y <= TOP + 0.01
    }

    fn page_is_empty(&self) -> bool {
        self.page.ops.is_empty() && self.at_top()
    }

    fn new_page(&mut self) {
        self.pages.push(std::mem::take(&mut self.page));
        self.y = TOP;
    }

    fn finish(mut self) -> Vec<PageOps> {
        if !self.page_is_empty() || self.pages.is_empty() {
            self.pages.push(std::mem::take(&mut self.page));
        }
        self.pages
    }

    fn baseline(&self, top: f32, line_height: f32, size: f32) -> f32 {
        let body = &self.fonts.faces[self.fonts.chain[0]];
        let content = (body.ascender - body.descender) * size;
        top + (line_height - content) / 2.0 + body.ascender * size
    }

    /// Draw one line whose box starts at `top`; returns nothing, positions
    /// follow from the paragraph geometry.
    #[allow(clippy::too_many_arguments)]
    fn draw_line(
        &mut self,
        shaped: &Shaped,
        para: &Para,
        line: &Line,
        first: bool,
        x0: f32,
        width: f32,
        top: f32,
    ) {
        let indent = if first { para.first_indent } else { 0.0 };
        let available = width - para.left - para.right - indent;
        let order = in_reading_order(shaped, line);
        let (offset, extra) = distribute(shaped, line, &order, available, para.align);
        let baseline = self.baseline(top, para.line_height, para.size);
        let mut x = x0 + para.left + offset;
        if !begins_at_the_right(shaped, &order) {
            x += indent;
        }
        let mut index = 0;
        while index < order.len() {
            let first = &shaped.clusters[order[index]];
            let (face, style, level) = (first.face, first.style, first.level);
            let start_x = x;
            let mut glyphs = Vec::new();
            let size = first.size;
            while let Some(cluster) = order.get(index).map(|&at| &shaped.clusters[at])
                && (cluster.face, cluster.style, cluster.level) == (face, style, level)
            {
                let gap = extra[index];
                let last = cluster.glyphs.len().saturating_sub(1);
                for (position, glyph) in cluster.glyphs.iter().enumerate() {
                    let advance = glyph.advance + if position == last { gap / size } else { 0.0 };
                    glyphs.push(KrillaGlyph::new(
                        GlyphId::new(u32::from(glyph.id)),
                        advance,
                        glyph.x_offset,
                        glyph.y_offset,
                        0.0,
                        glyph.range.clone(),
                        None,
                    ));
                    x += advance * size;
                }
                index += 1;
            }
            let text_style = &self.styles[style];
            let run_width = x - start_x;
            let inline_wash = if text_style.highlight {
                Some([254, 240, 138])
            } else if text_style.code && para.shade.is_none() {
                Some([242, 242, 240])
            } else {
                None
            };
            if let Some(rgb) = inline_wash
                && run_width > 0.0
            {
                self.page.ops.push(Op::Rect {
                    x: start_x,
                    y: baseline - size * 0.82,
                    w: run_width,
                    h: size * 1.08,
                    color: Some(rgb),
                });
            }
            if text_style.underline {
                self.page.ops.push(Op::Rect {
                    x: start_x,
                    y: baseline + size * 0.14,
                    w: run_width,
                    h: size * 0.05,
                    color: None,
                });
            }
            if text_style.strike {
                self.page.ops.push(Op::Rect {
                    x: start_x,
                    y: baseline - size * 0.32,
                    w: run_width,
                    h: size * 0.05,
                    color: None,
                });
            }
            if let Some(href) = &text_style.href
                && let Some(rect) =
                    Rect::from_xywh(start_x, top, run_width.max(0.1), para.line_height)
            {
                self.page.links.push((rect, LinkTarget::Uri(href.clone())));
            }
            if !glyphs.is_empty() {
                self.page.ops.push(Op::Glyphs {
                    x: start_x,
                    y: baseline,
                    face,
                    size,
                    glyphs,
                    text: shaped.text.clone(),
                });
            }
        }
    }

    /// Lay out one paragraph with widow/orphan control.
    fn paragraph(&mut self, shaped: &Shaped, para: &Para, keep_height: f32) {
        let width = self.metrics.width;
        let lines = break_lines(
            shaped,
            width - para.left - para.right - para.first_indent,
            width - para.left - para.right,
        );
        let line_height = para.line_height;
        let bottom = self.metrics.bottom;
        if keep_height > 0.0
            && !self.page_is_empty()
            && self.y + lines.len() as f32 * line_height + keep_height > bottom + 0.01
        {
            self.new_page();
        }
        let mut index = 0;
        while index < lines.len() {
            let fit = (((bottom - self.y) / line_height) + 0.001).floor().max(0.0) as usize;
            let remaining = lines.len() - index;
            let mut take = remaining.min(fit);
            if take < remaining {
                if take == 0 || (index == 0 && take < 2 && !self.page_is_empty()) {
                    if self.page_is_empty() {
                        take = 1;
                    } else {
                        self.new_page();
                        continue;
                    }
                } else if remaining - take == 1 && take >= 2 {
                    take -= 1;
                }
            }
            if let Some(rgb) = para.shade {
                let box_x = self.metrics.left + para.left - 6.0;
                let box_w = (width - para.left - para.right + 12.0).max(12.0);
                let box_h = take as f32 * line_height + 4.0;
                self.page.ops.push(Op::Rect {
                    x: box_x,
                    y: self.y - 2.0,
                    w: box_w,
                    h: box_h,
                    color: Some(rgb),
                });
            }
            for (offset, line) in lines[index..index + take].iter().enumerate() {
                let top = self.y;
                self.draw_line(
                    shaped,
                    para,
                    line,
                    index + offset == 0,
                    self.metrics.left,
                    width,
                    top,
                );
                self.y += line_height;
            }
            index += take;
            if index < lines.len() {
                self.new_page();
            }
        }
    }

    fn table(
        &mut self,
        shaped: &[Shaped],
        paras: &[Para],
        cells: &[Vec<usize>],
        left: f32,
        right: f32,
    ) {
        if cells.is_empty() || cells[0].is_empty() {
            return;
        }
        let cols = cells[0].len();
        let table_x = self.metrics.left + left;
        let table_w = (self.metrics.width - left - right).max(36.0);
        let col_w = table_w / cols as f32;
        let pad_x = 5.0_f32;
        let pad_y = 4.0_f32;
        let inner_w = (col_w - 2.0 * pad_x).max(12.0);
        let border = Some([214, 211, 209]);
        let rule = 0.5_f32;
        for row in cells {
            let row_lines: Vec<Vec<Line>> = row
                .iter()
                .map(|&idx| break_lines(&shaped[idx], inner_w, inner_w))
                .collect();
            let line_h = row
                .first()
                .map(|&idx| paras[idx].line_height)
                .unwrap_or(self.metrics.leading);
            let max_lines = row_lines.iter().map(Vec::len).max().unwrap_or(1).max(1);
            let page_cap = (((self.metrics.bottom - TOP - 2.0 * pad_y) / line_h)
                .floor()
                .max(1.0)) as usize;
            let mut line_start = 0;
            while line_start < max_lines {
                let remaining = max_lines - line_start;
                let fit = (((self.metrics.bottom - self.y - 2.0 * pad_y) / line_h + 0.001)
                    .floor()
                    .max(0.0)) as usize;
                let take = if remaining <= fit {
                    remaining
                } else if !self.page_is_empty() && remaining <= page_cap {
                    self.new_page();
                    remaining
                } else if fit == 0 {
                    if self.page_is_empty() {
                        1
                    } else {
                        self.new_page();
                        continue;
                    }
                } else {
                    fit.min(remaining)
                };
                let row_top = self.y;
                let slice_h = take as f32 * line_h + 2.0 * pad_y;
                self.page.ops.push(Op::Rect {
                    x: table_x,
                    y: row_top,
                    w: table_w,
                    h: rule,
                    color: border,
                });
                self.page.ops.push(Op::Rect {
                    x: table_x,
                    y: row_top + slice_h,
                    w: table_w,
                    h: rule,
                    color: border,
                });
                for col in 0..=cols {
                    self.page.ops.push(Op::Rect {
                        x: table_x + col as f32 * col_w,
                        y: row_top,
                        w: rule,
                        h: slice_h,
                        color: border,
                    });
                }
                for (col_idx, (&para_idx, cell_lines)) in row.iter().zip(&row_lines).enumerate() {
                    let cell_x = table_x + col_idx as f32 * col_w + pad_x;
                    let cell_para = Para {
                        left: 0.0,
                        right: 0.0,
                        first_indent: 0.0,
                        shade: None,
                        ..paras[para_idx].geometry()
                    };
                    let end = (line_start + take).min(cell_lines.len());
                    if line_start < end {
                        for (offset, line) in cell_lines[line_start..end].iter().enumerate() {
                            self.draw_line(
                                &shaped[para_idx],
                                &cell_para,
                                line,
                                line_start + offset == 0,
                                cell_x,
                                inner_w,
                                row_top + pad_y + offset as f32 * cell_para.line_height,
                            );
                        }
                    }
                }
                self.y += slice_h;
                line_start += take;
                if line_start < max_lines {
                    self.new_page();
                }
            }
        }
    }

    fn space(&mut self, height: f32) {
        if self.at_top() {
            return;
        }
        if self.y + height > self.metrics.bottom {
            self.new_page();
        } else {
            self.y += height;
        }
    }
}

fn numbers_para(text: &str, face: usize, style: usize) -> Vec<FontRun> {
    vec![FontRun {
        range: 0..text.len(),
        face,
        style,
    }]
}

/// The PDF, and the characters of the book no installed font can draw.
pub(crate) fn write(book: &Book<'_>, database: &Database) -> Result<(Vec<u8>, Vec<char>), String> {
    let cjk = book.language.is_cjk();
    let compress = matches!(
        book.language,
        Language::SimplifiedChinese | Language::Japanese
    );
    let mut fonts = FontSet::resolve(
        database,
        book.language,
        book.source.preferred_font.as_deref(),
    )?;
    let metrics = Metrics::new(cjk);
    let mut builder = Builder {
        book,
        metrics,
        cjk,
        styles: Vec::new(),
        paras: Vec::new(),
        flow: Vec::new(),
        anchors: Vec::new(),
        image_index: 0,
    };
    let with_toc = book
        .sections()
        .iter()
        .filter(|section| matches!(section, Section::Chapter { .. }))
        .count()
        > 1
        && book.sections().iter().any(|section| {
            matches!(
                section,
                Section::Chapter {
                    show_title: true,
                    ..
                }
            )
        });

    // Front matter paragraphs.
    let title_para = {
        let size = if cjk { 24.0 } else { 26.0 };
        builder.plain_para(
            book.title(),
            TextStyle::bold(size),
            Align::Center,
            size * 1.5,
        )
    };
    let author_para = (!book.author().is_empty()).then(|| {
        builder.plain_para(
            book.author(),
            TextStyle::plain(13.0),
            Align::Center,
            13.0 * 1.6,
        )
    });
    let contents_para = with_toc.then(|| {
        builder.plain_para(
            book.language.contents_label(),
            TextStyle::bold(16.0),
            Align::Center,
            24.0,
        )
    });
    builder.build_body(with_toc);
    let number_style = builder.style(TextStyle::plain(9.0));
    let toc_number_style = builder.style(TextStyle::plain(builder.metrics.body));
    let Builder {
        metrics,
        styles,
        mut paras,
        flow,
        mut anchors,
        ..
    } = builder;

    // Phase A: pick faces (mutates the font set). Phase B: shape.
    for para in &mut paras {
        para.runs = font_runs(&mut fonts, database, &para.text, &para.spans, &styles, cjk);
    }
    let number_face = fonts.face_for(database, '0', true, cjk);
    let fonts = fonts;
    let mut shaper = Shaper::new(&fonts);
    let shaped: Vec<Shaped> = paras
        .iter()
        .map(|para| shaper.shape(&para.text, &para.runs, &styles, compress))
        .collect();

    // Body.
    let mut pager = Pager::new(&metrics, &fonts, &styles);
    for (index, item) in flow.iter().enumerate() {
        match item {
            Flow::NewPage => {
                if !pager.page_is_empty() {
                    pager.new_page();
                }
            }
            Flow::Part { para, anchor } => {
                let para_ref = &paras[*para];
                pager.y = PAGE_H * 0.36;
                anchors[*anchor].page = pager.pages.len();
                anchors[*anchor].y = pager.y;
                pager.paragraph(&shaped[*para], para_ref, 0.0);
                pager.new_page();
            }
            Flow::Chapter { anchor } => {
                anchors[*anchor].page = pager.pages.len();
                anchors[*anchor].y = pager.y;
            }
            Flow::Space(height) => pager.space(*height),
            Flow::Blank(height) => {
                if !pager.at_top() {
                    pager.space(*height);
                }
            }
            Flow::Para {
                para,
                keep,
                space_after,
            } => {
                let next_height = if *keep > 0 {
                    flow[index + 1..]
                        .iter()
                        .find_map(|next| match next {
                            Flow::Para { para, .. } => Some(paras[*para].line_height),
                            Flow::Blank(height) => Some(*height),
                            _ => None,
                        })
                        .map(|height| height * *keep as f32 + space_after)
                        .unwrap_or(0.0)
                } else {
                    0.0
                };
                pager.paragraph(&shaped[*para], &paras[*para], next_height);
            }
            Flow::Table { cells, left, right } => {
                pager.table(&shaped, &paras, cells, *left, *right);
            }
            Flow::Image {
                index,
                w,
                h,
                left,
                right,
                caption,
            } => {
                let cap_gap = 0.3 * metrics.leading;
                let cap_keep = caption.map_or(0.0, |cp| {
                    let p = &paras[cp];
                    let avail = (metrics.width - p.left - p.right).max(12.0);
                    let lines = break_lines(&shaped[cp], avail, avail);
                    cap_gap + (lines.len().min(2) as f32) * p.line_height
                });
                if !pager.page_is_empty() && pager.y + *h + cap_keep > metrics.bottom + 0.01 {
                    pager.new_page();
                }
                let avail_w = (metrics.width - *left - *right).max(*w);
                let x = metrics.left + *left + (avail_w - *w) / 2.0;
                pager.page.ops.push(Op::Image {
                    index: *index,
                    x,
                    y: pager.y,
                    w: *w,
                    h: *h,
                });
                pager.y += *h;
                if let Some(cp) = caption {
                    pager.space(cap_gap);
                    pager.paragraph(&shaped[*cp], &paras[*cp], 0.0);
                }
            }
        }
    }
    let mut body_pages = pager.finish();

    // Page numbers in the body footer.
    for (index, page) in body_pages.iter_mut().enumerate() {
        let label = (index + 1).to_string();
        let runs = numbers_para(&label, number_face, number_style);
        let number = shaper.shape(&label, &runs, &styles, false);
        let width: f32 = number.clusters.iter().map(|cluster| cluster.width).sum();
        let line = Line {
            start: 0,
            end: number.clusters.len(),
            width,
            last: true,
        };
        let para = Para {
            text: label.clone(),
            spans: Vec::new(),
            runs: Vec::new(),
            size: 9.0,
            line_height: 12.0,
            align: Align::Center,
            first_indent: 0.0,
            left: 0.0,
            right: 0.0,
            shade: None,
        };
        let mut footer = Pager::new(&metrics, &fonts, &styles);
        let top = FOOTER_BASELINE - footer.baseline(0.0, 12.0, 9.0);
        footer.draw_line(
            &number,
            &para,
            &line,
            true,
            metrics.left,
            metrics.width,
            top,
        );
        page.ops.append(&mut footer.page.ops);
    }

    // Front matter: cover, title page, contents.
    let mut front: Vec<PageOps> = Vec::new();
    if let Some(cover) = &book.cover {
        let (w, h) = (cover.width as f32, cover.height as f32);
        let scale = (PAGE_W / w).min(PAGE_H / h);
        let (w, h) = (w * scale, h * scale);
        front.push(PageOps {
            ops: vec![Op::Cover {
                x: (PAGE_W - w) / 2.0,
                y: (PAGE_H - h) / 2.0,
                w,
                h,
            }],
            links: Vec::new(),
        });
    }
    {
        let mut title_page = Pager::new(&metrics, &fonts, &styles);
        title_page.y = PAGE_H * 0.30;
        title_page.paragraph(&shaped[title_para], &paras[title_para], 0.0);
        if let Some(author) = author_para {
            title_page.y += 2.0 * metrics.leading;
            title_page.paragraph(&shaped[author], &paras[author], 0.0);
        }
        front.extend(title_page.finish());
    }
    let mut toc_pages: Vec<PageOps> = Vec::new();
    if let Some(contents) = contents_para {
        let mut toc = Pager::new(&metrics, &fonts, &styles);
        toc.y = TOP + metrics.leading;
        toc.paragraph(&shaped[contents], &paras[contents], 0.0);
        toc.y += metrics.leading;
        let right = metrics.left + metrics.width;
        for anchor in &anchors {
            let Some(entry) = anchor.toc_para else {
                continue;
            };
            let para = &paras[entry];
            if anchor.act && !toc.at_top() {
                toc.space(0.5 * metrics.leading);
            }
            let label = (anchor.page + 1).to_string();
            let runs = numbers_para(&label, number_face, toc_number_style);
            let number = shaper.shape(&label, &runs, &styles, false);
            let number_width: f32 = number.clusters.iter().map(|cluster| cluster.width).sum();
            let reserve = number_width + 2.5 * metrics.body;
            let narrow = Para {
                right: reserve,
                ..para.geometry()
            };
            let lines = break_lines(
                &shaped[entry],
                metrics.width - narrow.left - narrow.right,
                metrics.width - narrow.left - narrow.right,
            );
            let needed = lines.len() as f32 * para.line_height;
            if toc.y + needed > metrics.bottom {
                toc.new_page();
            }
            let entry_top = toc.y;
            let page_index = toc.pages.len();
            for (index, line) in lines.iter().enumerate() {
                let top = toc.y;
                toc.draw_line(
                    &shaped[entry],
                    &narrow,
                    line,
                    index == 0,
                    metrics.left,
                    metrics.width,
                    top,
                );
                if index + 1 == lines.len() {
                    let baseline = toc.baseline(top, para.line_height, para.size);
                    let text_end = metrics.left + narrow.left + line.width;
                    let number_x = right - number_width;
                    if number_x - text_end > metrics.body {
                        toc.page.ops.push(Op::Dots {
                            x1: text_end + 0.5 * metrics.body,
                            x2: number_x - 0.5 * metrics.body,
                            y: baseline - 0.5,
                        });
                    }
                    let number_para = Para {
                        text: String::new(),
                        spans: Vec::new(),
                        runs: Vec::new(),
                        size: para.size,
                        line_height: para.line_height,
                        align: Align::Right,
                        first_indent: 0.0,
                        left: 0.0,
                        right: 0.0,
                        shade: None,
                    };
                    let number_line = Line {
                        start: 0,
                        end: number.clusters.len(),
                        width: number_width,
                        last: true,
                    };
                    toc.draw_line(
                        &number,
                        &number_para,
                        &number_line,
                        true,
                        metrics.left,
                        metrics.width,
                        top,
                    );
                }
                toc.y += para.line_height;
            }
            if toc.pages.len() == page_index
                && let Some(rect) =
                    Rect::from_xywh(metrics.left, entry_top, metrics.width, toc.y - entry_top)
            {
                toc.page.links.push((
                    rect,
                    LinkTarget::Body {
                        page: anchor.page,
                        y: anchor.y,
                    },
                ));
            }
        }
        toc_pages = toc.finish();
    }
    front.extend(toc_pages);
    let front_count = front.len();

    // Render.
    let mut document = Document::new();
    let all = front.into_iter().chain(body_pages);
    for (absolute, page_ops) in all.enumerate() {
        let mut settings = PageSettings::from_wh(PAGE_W, PAGE_H).ok_or("invalid page size")?;
        if absolute == 0 && front_count > 0 {
            settings = settings.with_page_label(PageLabel::new(
                Some(NumberingStyle::LowerRoman),
                None,
                NonZeroU32::new(1),
            ));
        } else if absolute == front_count {
            settings = settings.with_page_label(PageLabel::new(
                Some(NumberingStyle::Arabic),
                None,
                NonZeroU32::new(1),
            ));
        }
        let mut page = document.start_page_with(settings);
        for (rect, target) in page_ops.links {
            let target = match target {
                LinkTarget::Uri(uri) => Target::Action(Action::Link(LinkAction::new(uri))),
                LinkTarget::Body { page, y } => Target::Destination(
                    XyzDestination::new(front_count + page, Point::from_xy(0.0, y)).into(),
                ),
            };
            page.add_annotation(Annotation::new_link(
                LinkAnnotation::new(rect, target),
                None,
            ));
        }
        let mut surface = page.surface();
        for op in page_ops.ops {
            match op {
                Op::Glyphs {
                    x,
                    y,
                    face,
                    size,
                    glyphs,
                    text,
                } => {
                    let face = &fonts.faces[face];
                    surface.set_fill(Some(Fill::default()));
                    if face.synthetic_bold {
                        surface.set_stroke(Some(Stroke {
                            width: size * 0.035,
                            line_join: LineJoin::Round,
                            ..Stroke::default()
                        }));
                    }
                    if face.synthetic_italic {
                        // A 12° slant around the baseline origin.
                        surface.push_transform(&Transform::from_row(1.0, 0.0, -0.21, 1.0, x, y));
                        surface.draw_glyphs(
                            Point::from_xy(0.0, 0.0),
                            &glyphs,
                            face.font.clone(),
                            &text,
                            size,
                            false,
                        );
                        surface.pop();
                    } else {
                        surface.draw_glyphs(
                            Point::from_xy(x, y),
                            &glyphs,
                            face.font.clone(),
                            &text,
                            size,
                            false,
                        );
                    }
                    surface.set_stroke(None);
                }
                Op::Rect { x, y, w, h, color } => {
                    let mut path = PathBuilder::new();
                    if let Some(rect) = Rect::from_xywh(x, y, w.max(0.1), h.max(0.1)) {
                        path.push_rect(rect);
                    }
                    if let Some(path) = path.finish() {
                        let fill = match color {
                            Some([r, g, b]) => Fill {
                                paint: rgb::Color::new(r, g, b).into(),
                                ..Fill::default()
                            },
                            None => Fill::default(),
                        };
                        surface.set_fill(Some(fill));
                        surface.draw_path(&path);
                    }
                }
                Op::Dots { x1, x2, y } => {
                    let mut path = PathBuilder::new();
                    path.move_to(x1, y);
                    path.line_to(x2, y);
                    if let Some(path) = path.finish() {
                        surface.set_fill(None);
                        surface.set_stroke(Some(Stroke {
                            width: 0.9,
                            line_cap: LineCap::Round,
                            dash: Some(StrokeDash {
                                array: vec![0.0, 3.0],
                                offset: 0.0,
                            }),
                            ..Stroke::default()
                        }));
                        surface.draw_path(&path);
                        surface.set_stroke(None);
                    }
                }
                Op::Cover { x, y, w, h } => {
                    let Some(cover) = &book.cover else { continue };
                    let data = cover.bytes.clone().into();
                    let image = if cover.png {
                        Image::from_png(data, true)
                    } else {
                        Image::from_jpeg(data, true)
                    }
                    .map_err(|error| format!("cover image: {error}"))?;
                    let size = Size::from_wh(w, h).ok_or("invalid cover size")?;
                    surface.push_transform(&Transform::from_translate(x, y));
                    surface.draw_image(image, size);
                    surface.pop();
                }
                Op::Image { index, x, y, w, h } => {
                    let Some(img) = book.images.get(index) else {
                        continue;
                    };
                    let data = img.bytes.clone().into();
                    let image = if img.png {
                        Image::from_png(data, true)
                    } else {
                        Image::from_jpeg(data, true)
                    }
                    .map_err(|error| format!("inline image: {error}"))?;
                    let size = Size::from_wh(w, h).ok_or("invalid inline image size")?;
                    surface.push_transform(&Transform::from_translate(x, y));
                    surface.draw_image(image, size);
                    surface.pop();
                }
            }
        }
        surface.finish();
        page.finish();
    }

    let mut outline = Outline::new();
    if book.has_tree_depths() {
        let fold_stack =
            |stack: &mut Vec<(u8, OutlineNode)>, min_depth: Option<u8>, outline: &mut Outline| {
                while stack
                    .last()
                    .is_some_and(|(d, _)| min_depth.is_none_or(|m| *d >= m))
                {
                    let (_, node) = stack.pop().expect("checked non-empty");
                    if let Some((_, parent)) = stack.last_mut() {
                        parent.push_child(node);
                    } else {
                        outline.push_child(node);
                    }
                }
            };
        let mut stack: Vec<(u8, OutlineNode)> = Vec::new();
        for anchor in &anchors {
            let destination =
                XyzDestination::new(front_count + anchor.page, Point::from_xy(0.0, anchor.y));
            let node = OutlineNode::new(anchor.title.clone(), destination);
            let d = anchor.depth.unwrap_or(0);
            fold_stack(&mut stack, Some(d), &mut outline);
            stack.push((d, node));
        }
        fold_stack(&mut stack, None, &mut outline);
    } else {
        let mut act_node: Option<OutlineNode> = None;
        for anchor in &anchors {
            let destination =
                XyzDestination::new(front_count + anchor.page, Point::from_xy(0.0, anchor.y));
            let node = OutlineNode::new(anchor.title.clone(), destination);
            if anchor.act {
                if let Some(previous) = act_node.take() {
                    outline.push_child(previous);
                }
                act_node = Some(node);
            } else if let Some(act) = act_node.as_mut() {
                act.push_child(node);
            } else {
                outline.push_child(node);
            }
        }
        if let Some(previous) = act_node.take() {
            outline.push_child(previous);
        }
    }
    document.set_outline(outline);

    let stamp = &book.modified;
    let mut metadata = Metadata::new()
        .title(book.title().to_string())
        .language(book.language.tag().to_string())
        .creator("Drifting".to_string())
        .creation_date(
            DateTime::new(stamp.year)
                .month(stamp.month)
                .day(stamp.day)
                .hour(stamp.hour)
                .minute(stamp.minute)
                .second(stamp.second)
                .utc_offset_hour(0)
                .utc_offset_minute(0),
        );
    if !book.author().is_empty() {
        metadata = metadata.authors(vec![book.author().to_string()]);
    }
    document.set_metadata(metadata);
    document
        .finish()
        .map(|bytes| (bytes, fonts.undrawn.clone()))
        .map_err(|error| format!("could not write the PDF: {error:?}"))
}

/// Which installed faces a book uses (PostScript names of the body face and
/// the Latin face), or why none can set it.
pub(crate) fn body_font_names(
    book: &Book<'_>,
    database: &Database,
) -> Result<(String, Option<String>), String> {
    let fonts = FontSet::resolve(
        database,
        book.language,
        book.source.preferred_font.as_deref(),
    )?;
    let body = fonts.faces[fonts.chain[0]].post_script_name.clone();
    let latin = fonts
        .latin
        .map(|face| fonts.faces[face].post_script_name.clone());
    Ok((body, latin))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manuscript::Manuscript;
    use crate::manuscript::text::Timestamp;

    fn cell(text: &str) -> Vec<Run> {
        vec![Run {
            text: text.into(),
            ..Run::default()
        }]
    }

    /// The bold of each cell's words, row by row.
    fn cell_bold(header: bool) -> Vec<Vec<bool>> {
        let source = Manuscript {
            title: "合成书稿".into(),
            author: String::new(),
            identifier: "synthetic".into(),
            modified: "2026-12-17T08:00:00Z".into(),
            locale: "zh-CN".into(),
            preferred_font: None,
            cover: None,
            sections: Vec::new(),
            lost: Vec::new(),
        };
        let book = Book {
            source: &source,
            language: Language::SimplifiedChinese,
            modified: Timestamp::parse(&source.modified).unwrap(),
            cover: None,
            images: Vec::new(),
        };
        let mut builder = Builder {
            book: &book,
            metrics: Metrics::new(true),
            cjk: true,
            styles: Vec::new(),
            paras: Vec::new(),
            flow: Vec::new(),
            anchors: Vec::new(),
            image_index: 0,
        };
        let table = Block::Table {
            rows: vec![
                vec![cell("人物"), cell("称呼")],
                vec![cell("林深"), cell("船长")],
            ],
            header,
        };
        builder.blocks(&[table], 0.0, None, &mut true);
        let Some(Flow::Table { cells, .. }) = builder
            .flow
            .iter()
            .find(|f| matches!(f, Flow::Table { .. }))
        else {
            panic!("no table");
        };
        cells
            .iter()
            .map(|row| {
                row.iter()
                    .map(|&para| {
                        builder.paras[para]
                            .spans
                            .iter()
                            .all(|(_, style)| builder.styles[*style].bold)
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn a_header_rows_words_are_bold() {
        assert_eq!(cell_bold(true), [[true, true], [false, false]]);
        assert_eq!(cell_bold(false), [[false, false], [false, false]]);
    }

    /// U+0378 is no character: no font has it, only Apple's last resort,
    /// whose box is what must not go into a book unsaid (EXP-009). Joiners
    /// are not missed.
    #[test]
    fn what_no_font_can_draw_is_told() {
        let source = Manuscript {
            title: "合成书稿".into(),
            author: String::new(),
            identifier: "synthetic".into(),
            modified: "2026-12-17T08:00:00Z".into(),
            locale: "zh-CN".into(),
            preferred_font: None,
            cover: None,
            sections: vec![Section::Chapter {
                title: "雨".into(),
                show_title: true,
                depth: None,
                blocks: vec![Block::Paragraph {
                    runs: cell("雨\u{378}夜\u{378}，a\u{200d}b\n\u{3000}完。\u{fe0f}"),
                    align: Align::Justify,
                    indent: 0,
                }],
            }],
            lost: Vec::new(),
        };
        let made =
            crate::manuscript::render_reporting(&source, crate::manuscript::Format::Pdf).unwrap();
        assert_eq!(made.undrawn, ['\u{378}']);
        let docx =
            crate::manuscript::render_reporting(&source, crate::manuscript::Format::Docx).unwrap();
        assert!(docx.undrawn.is_empty());
    }
    /// EXP-009: an Arabic word was drawn from left to right, each letter on
    /// its own.
    #[test]
    fn arabic_is_joined_and_drawn_from_right_to_left() {
        let word = "\u{645}\u{631}\u{62d}\u{628}";
        let text = format!("他说{word}完");
        let database = system_fonts();
        let Ok(mut fonts) = FontSet::resolve(database, Language::SimplifiedChinese, None) else {
            if cfg!(target_os = "macos") {
                panic!("macOS has a font for the text");
            }
            return;
        };
        let styles = [TextStyle::plain(12.0)];
        let runs = |fonts: &mut FontSet, text: &str| {
            font_runs(fonts, database, text, &[(0..text.len(), 0)], &styles, true)
        };
        let whole = runs(&mut fonts, &text);
        let alone: Vec<(String, Vec<FontRun>)> = word
            .chars()
            .map(|c| (c.to_string(), runs(&mut fonts, &c.to_string())))
            .collect();
        let mut shaper = Shaper::new(&fonts);
        let shaped = shaper.shape(&text, &whole, &styles, false);
        let line = &break_lines(&shaped, 500.0, 500.0)[0];
        let drawn: Vec<usize> = in_reading_order(&shaped, line)
            .into_iter()
            .map(|at| shaped.clusters[at].glyphs[0].range.start)
            .collect();
        let (from, to) = ("他说".len(), "他说".len() + word.len());
        assert_eq!(drawn[..2], [0, "他".len()]);
        assert_eq!(drawn.last(), Some(&to));
        let inside = &drawn[2..drawn.len() - 1];
        assert!(inside.is_sorted_by(|a, b| a > b), "{inside:?}");
        assert!(inside.iter().all(|at| (from..to).contains(at)));
        // The letters take the shapes they have inside a word.
        let ids = |shaped: &Shaped| -> Vec<u16> {
            let glyphs = shaped.clusters.iter().flat_map(|c| &c.glyphs);
            glyphs.map(|g| g.id).collect()
        };
        let joined = ids(&shaped);
        let apart: Vec<u16> = alone
            .iter()
            .flat_map(|(c, runs)| ids(&shaper.shape(c, runs, &styles, false)))
            .collect();
        // A system without a font for it draws no letter either way.
        if apart.iter().all(|id| *id != 0) {
            assert!(apart.iter().any(|id| !joined.contains(id)));
        }
    }
}
