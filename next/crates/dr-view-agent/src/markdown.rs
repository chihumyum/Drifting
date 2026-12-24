//! GPUI Markdown renderer for Agent replies and Working Memory.
//!
//! Renders headings, paragraphs, bullet/ordered lists, fenced code blocks,
//! blockquotes (using soft wash rather than an inset-left vertical accent bar),
//! horizontal rules, GFM pipe tables, inline emphasis/code/strike, external
//! `http(s)://` links, and clickable `drifting:` deep links into the open book.
//!
//! Every run of inline text is one [`dr_ui::selectable`] element: in the
//! panel each is a piece of its message ([`Pieces`]), so a drag selects
//! across paragraphs, list items and table cells and ⌘C copies the words
//! (2026-12-17). The text holds no focusable child controls, so disclosure
//! Tab order in the transcript stays deterministic.

use std::{ops::Range, rc::Rc};

use dr_model::id::BlockId;
use dr_shell::nav::Target;
use dr_ui::{
    Theme,
    fonts::{Role, weight},
    selectable::{Joint, OnLink, SelectableText, TextSelection, selectable},
    style::DrStyled as _,
    tokens::radius,
};
use gpui::{
    AnyElement, App, ElementId, FontStyle, HighlightStyle, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StrikethroughStyle, Styled as _, UnderlineStyle, Window, div,
    prelude::FluentBuilder as _, px,
};

/// What a `drifting:` link in a reply names.
#[derive(Clone, Debug, PartialEq)]
pub enum LinkTo {
    Page(Target),
    /// A comment, by its id: where it stands is the book's to say.
    Comment(String),
}

/// Where a `drifting:` link in a reply goes.
#[derive(Clone, Debug, PartialEq)]
pub struct DeepLink {
    pub to: LinkTo,
    /// For a link into an entry's prose module: the first and last
    /// paragraph to show, by the block ids `prose.read` and `entry.search`
    /// give.
    pub blocks: Option<(BlockId, BlockId)>,
}

impl DeepLink {
    pub fn page(target: Target) -> Self {
        Self {
            to: LinkTo::Page(target),
            blocks: None,
        }
    }

    /// The same for two links to the same place.
    pub fn key(&self) -> String {
        let place = match &self.to {
            LinkTo::Page(target) => target.key(),
            LinkTo::Comment(id) => format!("comment:{id}"),
        };
        match &self.blocks {
            Some((first, last)) => format!("{place}#{first}..{last}"),
            None => place,
        }
    }
}

pub type OpenLinkFn = Rc<dyn Fn(DeepLink, &mut Window, &mut App)>;

/// Parses a `drifting:` deep link.
///
/// Supported forms:
/// - `drifting:entry/<id>` or `drifting://entry/<id>`
/// - `drifting:entry/<id>/<module>`
/// - `drifting:entry/<id>/<module>#<block>` or
///   `drifting:entry/<id>/<module>#<first block>..<last block>`: those
///   paragraphs of the prose module
/// - `drifting:material/<id>` or `drifting:asset/<id>`
/// - `drifting:comment/<id>`
/// - `drifting:template/<id>`
/// - `drifting:book-view/<id>` or `drifting:timeline/<id>`
pub fn parse_drifting_link(url: &str) -> Option<DeepLink> {
    let rest = url
        .strip_prefix("drifting://")
        .or_else(|| url.strip_prefix("drifting:"))?;
    let (rest, fragment) = rest
        .split_once('#')
        .map_or((rest, None), |(r, f)| (r, Some(f)));
    let rest = rest.trim_start_matches('/');
    let mut parts = rest.splitn(3, '/');
    let kind = parts.next()?;
    let id = parts.next()?.trim();
    if id.is_empty() {
        return None;
    }
    let extra = parts.next().map(str::trim).filter(|s| !s.is_empty());
    if kind == "comment" {
        return (extra.is_none() && fragment.is_none()).then(|| DeepLink {
            to: LinkTo::Comment(id.to_owned()),
            blocks: None,
        });
    }
    let key = match kind {
        "entry" | "chapter" | "element" => match extra {
            Some(module) => format!("entry:{id}/{module}"),
            None => format!("entry:{id}"),
        },
        "material" | "asset" => format!("material:{id}"),
        "template" => format!("template:{id}"),
        "book-view" | "timeline" | "timeline-view" => format!("book-view:{id}"),
        _ => return None,
    };
    let target = Target::from_key(&key)?;
    let blocks = match fragment {
        None => None,
        // Only a module's paragraphs have an address.
        Some(f) => {
            if !matches!(
                target,
                Target::Entry {
                    module: Some(_),
                    ..
                }
            ) {
                return None;
            }
            let (a, b) = f.split_once("..").unwrap_or((f, f));
            Some((
                BlockId::parse(a.trim()).ok()?,
                BlockId::parse(b.trim()).ok()?,
            ))
        }
    };
    Some(DeepLink {
        to: LinkTo::Page(target),
        blocks,
    })
}

/// A reply's words with its `drifting:` links as plain words.
pub fn without_links(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(mid) = rest.find("](drifting:") {
        let (Some(open), Some(close)) = (rest[..mid].rfind('['), rest[mid..].find(')')) else {
            break;
        };
        out.push_str(&rest[..open]);
        out.push_str(&rest[open + 1..mid]);
        rest = &rest[mid + close + 1..];
    }
    out + rest
}

/// The first line of a reply as it reads: no marks, links as their words; a
/// heading only when there is nothing else.
pub fn first_line(text: &str) -> String {
    let plain = |words: &str| -> String {
        (parse_inline(words).into_iter())
            .map(|segment| match segment {
                InlineSegment::Styled { text, .. } => text,
                InlineSegment::Link { label, .. } => label,
            })
            .collect()
    };
    let mut blocks = parse_blocks(text);
    blocks.sort_by_key(|block| matches!(block, Block::Heading { .. }));
    (blocks.into_iter())
        .map(|block| match block {
            Block::Heading { text, .. } | Block::Paragraph(text) => plain(&text),
            Block::Quote(lines) => lines.first().map(|line| plain(line)).unwrap_or_default(),
            Block::List { items } => items
                .first()
                .map(|(_, text)| plain(text))
                .unwrap_or_default(),
            Block::Table { headers, .. } => {
                let cells: Vec<_> = headers.iter().map(|cell| plain(cell)).collect();
                cells.join(" ")
            }
            Block::Code { code, .. } => code,
            Block::Rule => String::new(),
        })
        .find_map(|words| {
            let line = words.lines().map(str::trim).find(|line| !line.is_empty())?;
            Some(line.to_owned())
        })
        .unwrap_or_default()
}

/// The `drifting:` links a reply's Markdown holds, in reading order, each
/// with its words.
pub fn links(text: &str) -> Vec<(String, DeepLink)> {
    let mut out = Vec::new();
    let mut read = |words: &str| {
        for segment in parse_inline(words) {
            if let InlineSegment::Link { label, url } = segment
                && let Some(link) = parse_drifting_link(&url)
            {
                out.push((label, link));
            }
        }
    };
    for block in parse_blocks(text) {
        match block {
            Block::Heading { text, .. } | Block::Paragraph(text) => read(&text),
            Block::Quote(lines) => lines.iter().for_each(|line| read(line)),
            Block::List { items } => items.iter().for_each(|(_, text)| read(text)),
            Block::Table { headers, rows } => {
                headers
                    .iter()
                    .chain(rows.iter().flatten())
                    .for_each(|c| read(c));
            }
            Block::Code { .. } | Block::Rule => {}
        }
    }
    out
}

#[derive(Clone, Debug)]
enum Block {
    Heading {
        level: u8,
        text: String,
    },
    Paragraph(String),
    Code {
        lang: String,
        code: String,
    },
    Quote(Vec<String>),
    Rule,
    List {
        items: Vec<(String, String)>,
    },
    Table {
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
    },
}

fn parse_blocks(input: &str) -> Vec<Block> {
    let lines: Vec<&str> = input.lines().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let trimmed = lines[i].trim();
        if trimmed.is_empty() {
            i += 1;
            continue;
        }
        // Fenced code block
        if let Some(rest) = trimmed.strip_prefix("```") {
            let lang = rest.trim().to_owned();
            i += 1;
            let mut code = Vec::new();
            while i < lines.len() && !lines[i].trim_start().starts_with("```") {
                code.push(lines[i]);
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            out.push(Block::Code {
                lang,
                code: code.join("\n"),
            });
            continue;
        }
        // Horizontal rule
        if is_rule(trimmed) {
            out.push(Block::Rule);
            i += 1;
            continue;
        }
        // ATX Heading
        if let Some((level, text)) = parse_heading(trimmed) {
            out.push(Block::Heading {
                level,
                text: text.to_owned(),
            });
            i += 1;
            continue;
        }
        // GFM pipe table
        if trimmed.contains('|') && i + 1 < lines.len() && is_table_separator(lines[i + 1].trim()) {
            let headers = split_table_row(trimmed);
            i += 2;
            let mut rows = Vec::new();
            while i < lines.len() {
                let row = lines[i].trim();
                if row.is_empty() || !row.contains('|') {
                    break;
                }
                rows.push(split_table_row(row));
                i += 1;
            }
            out.push(Block::Table { headers, rows });
            continue;
        }
        // Blockquote
        if trimmed.starts_with('>') {
            let mut quote_lines = Vec::new();
            while i < lines.len() {
                let line = lines[i].trim();
                if let Some(stripped) = line.strip_prefix('>') {
                    quote_lines.push(stripped.trim_start().to_owned());
                    i += 1;
                } else {
                    break;
                }
            }
            out.push(Block::Quote(quote_lines));
            continue;
        }
        // Bullet or ordered list
        if let Some((ordered, marker, item)) = parse_list_item(lines[i]) {
            let mut items = vec![(marker, item)];
            i += 1;
            while i < lines.len() {
                if let Some((ord, m, it)) = parse_list_item(lines[i])
                    && ord == ordered
                {
                    items.push((m, it));
                    i += 1;
                } else {
                    break;
                }
            }
            out.push(Block::List { items });
            continue;
        }
        // Paragraph
        let mut para = vec![lines[i]];
        i += 1;
        while i < lines.len() {
            let next = lines[i].trim();
            if next.is_empty()
                || next.starts_with("```")
                || is_rule(next)
                || parse_heading(next).is_some()
                || next.starts_with('>')
                || parse_list_item(lines[i]).is_some()
                || (next.contains('|')
                    && i + 1 < lines.len()
                    && is_table_separator(lines[i + 1].trim()))
            {
                break;
            }
            para.push(lines[i]);
            i += 1;
        }
        out.push(Block::Paragraph(para.join("\n")));
    }
    out
}

fn is_rule(trimmed: &str) -> bool {
    if trimmed.len() < 3 {
        return false;
    }
    let bytes: Vec<char> = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    bytes.len() >= 3 && matches!(bytes[0], '-' | '*' | '_') && bytes.iter().all(|&c| c == bytes[0])
}

fn parse_heading(trimmed: &str) -> Option<(u8, &str)> {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if (1..=4).contains(&hashes) {
        let rest = &trimmed[hashes..];
        if let Some(text) = rest.strip_prefix(' ') {
            return Some((hashes as u8, text.trim_end_matches('#').trim()));
        }
    }
    None
}

fn is_table_separator(trimmed: &str) -> bool {
    if !trimmed.contains('-') || !trimmed.contains('|') {
        return false;
    }
    let cells = split_table_row(trimmed);
    !cells.is_empty()
        && cells.iter().all(|cell| {
            let c = cell.trim();
            !c.is_empty() && c.chars().all(|ch| matches!(ch, '-' | ':')) && c.contains('-')
        })
}

fn split_table_row(line: &str) -> Vec<String> {
    let s = line.trim().trim_start_matches('|').trim_end_matches('|');
    s.split('|').map(|c| c.trim().to_owned()).collect()
}

fn parse_list_item(line: &str) -> Option<(bool, String, String)> {
    let trimmed = line.trim_start();
    for prefix in ["- ", "* ", "+ "] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            return Some((false, "•".to_owned(), rest.to_owned()));
        }
    }
    let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && digits <= 4 {
        let after = &trimmed[digits..];
        if let Some(rest) = after.strip_prefix(". ") {
            return Some((true, format!("{}.", &trimmed[..digits]), rest.to_owned()));
        }
    }
    None
}

#[derive(Clone, Debug)]
enum InlineSegment {
    Styled {
        text: String,
        highlights: Vec<(Range<usize>, InlineKind)>,
    },
    Link {
        label: String,
        url: String,
    },
}

#[derive(Clone, Copy, Debug)]
enum InlineKind {
    Bold,
    Italic,
    Code,
    Strike,
}

fn parse_inline(text: &str) -> Vec<InlineSegment> {
    let mut segments: Vec<InlineSegment> = Vec::new();
    let mut plain = String::new();
    let mut highlights: Vec<(Range<usize>, InlineKind)> = Vec::new();
    let flush_styled = |segments: &mut Vec<InlineSegment>,
                        plain: &mut String,
                        highlights: &mut Vec<(Range<usize>, InlineKind)>| {
        if !plain.is_empty() {
            segments.push(InlineSegment::Styled {
                text: std::mem::take(plain),
                highlights: std::mem::take(highlights),
            });
        }
    };

    let mut rest = text;
    while !rest.is_empty() {
        // Inline code: `...`
        if let Some(after) = rest.strip_prefix('`')
            && let Some(end) = after.find('`')
            && end > 0
        {
            let start = plain.len();
            plain.push_str(&after[..end]);
            highlights.push((start..plain.len(), InlineKind::Code));
            rest = &after[end + 1..];
            continue;
        }
        // Bold: **...**
        if let Some(after) = rest.strip_prefix("**")
            && let Some(end) = after.find("**")
            && end > 0
        {
            let start = plain.len();
            plain.push_str(&after[..end]);
            highlights.push((start..plain.len(), InlineKind::Bold));
            rest = &after[end + 2..];
            continue;
        }
        // Strike: ~~...~~
        if let Some(after) = rest.strip_prefix("~~")
            && let Some(end) = after.find("~~")
            && end > 0
        {
            let start = plain.len();
            plain.push_str(&after[..end]);
            highlights.push((start..plain.len(), InlineKind::Strike));
            rest = &after[end + 2..];
            continue;
        }
        // Link: [label](url)
        if let Some(after) = rest.strip_prefix('[')
            && let Some(close_bracket) = after.find("](")
        {
            let label = &after[..close_bracket];
            let url_part = &after[close_bracket + 2..];
            if !label.is_empty()
                && let Some(close_paren) = url_part.find(')')
            {
                let url = url_part[..close_paren].trim();
                let valid =
                    parse_drifting_link(url).is_some() || crate::data::web_url(url).is_some();
                if valid {
                    flush_styled(&mut segments, &mut plain, &mut highlights);
                    segments.push(InlineSegment::Link {
                        label: label.to_owned(),
                        url: url.to_owned(),
                    });
                    rest = &url_part[close_paren + 1..];
                    continue;
                }
            }
        }
        // Italic: *...* (single asterisk, not followed by space)
        if let Some(after) = rest.strip_prefix('*')
            && !after.starts_with('*')
            && !after.starts_with(' ')
            && let Some(end) = after.find('*')
            && end > 0
        {
            let start = plain.len();
            plain.push_str(&after[..end]);
            highlights.push((start..plain.len(), InlineKind::Italic));
            rest = &after[end + 1..];
            continue;
        }
        // Consume one character
        let mut chars = rest.chars();
        if let Some(ch) = chars.next() {
            plain.push(ch);
            rest = chars.as_str();
        }
    }
    flush_styled(&mut segments, &mut plain, &mut highlights);
    segments
}

fn highlight_style(kind: InlineKind, window: &Window, cx: &App) -> HighlightStyle {
    let p = Theme::of(window, cx).palette;
    match kind {
        InlineKind::Bold => HighlightStyle {
            font_weight: Some(weight::SEMIBOLD),
            ..Default::default()
        },
        InlineKind::Italic => HighlightStyle {
            font_style: Some(FontStyle::Italic),
            ..Default::default()
        },
        InlineKind::Code => HighlightStyle {
            background_color: Some(p.wash_subtle()),
            color: Some(p.ink(1).solid()),
            ..Default::default()
        },
        InlineKind::Strike => HighlightStyle {
            strikethrough: Some(StrikethroughStyle {
                thickness: px(1.0),
                color: Some(p.ink(3).solid()),
            }),
            color: Some(p.ink(3).solid()),
            ..Default::default()
        },
    }
}

/// One message's words in the panel's selection: their group, and the
/// number the next piece takes (a message's text blocks number on, so a
/// drag crosses them).
pub struct Pieces {
    selection: TextSelection,
    group: SharedString,
    next: usize,
}

impl Pieces {
    pub fn new(selection: &TextSelection, group: impl Into<SharedString>) -> Self {
        Self {
            selection: selection.clone(),
            group: group.into(),
            next: 0,
        }
    }

    /// `text` as the message's next piece, after `joint`; its bounds are
    /// `<group>:p<n>` for tests.
    pub fn place(&mut self, text: SelectableText, joint: Joint) -> AnyElement {
        let n = self.next;
        self.next += 1;
        let selector = format!("{}:p{n}", self.group);
        div()
            .min_w_0()
            .debug_selector(move || selector)
            .child(text.in_selection(&self.selection, self.group.clone(), n, joint))
            .into_any_element()
    }
}

/// `text` as a piece when the words are selectable here.
fn place(pieces: &mut Option<&mut Pieces>, text: SelectableText, joint: Joint) -> AnyElement {
    match pieces {
        Some(pieces) => pieces.place(text, joint),
        None => text.into_any_element(),
    }
}

/// A run of inline Markdown as one text: its styles, its links and what
/// pressing them opens.
fn inline_text(
    id: &str,
    text: &str,
    on_open: &Option<OpenLinkFn>,
    window: &Window,
    cx: &App,
) -> SelectableText {
    let accent = Theme::of(window, cx).palette.accent;
    let mut words = String::new();
    let mut highlights = Vec::new();
    let mut links: Vec<(Range<usize>, OnLink)> = Vec::new();
    for seg in parse_inline(text) {
        match seg {
            InlineSegment::Styled {
                text,
                highlights: styles,
            } => {
                let base = words.len();
                words.push_str(&text);
                highlights.extend(styles.into_iter().map(|(range, kind)| {
                    (
                        range.start + base..range.end + base,
                        highlight_style(kind, window, cx),
                    )
                }));
            }
            InlineSegment::Link { label, url } => {
                let start = words.len();
                let deep = parse_drifting_link(&url);
                words.push_str(&label);
                highlights.push((
                    start..words.len(),
                    HighlightStyle {
                        color: Some(accent.solid()),
                        underline: Some(UnderlineStyle {
                            thickness: px(1.0),
                            // Under the words, not over them.
                            color: Some(accent.alpha(0.35)),
                            wavy: false,
                        }),
                        ..Default::default()
                    },
                ));
                let open: Option<OnLink> = match deep {
                    Some(link) => on_open.clone().map(|open| {
                        Rc::new(move |window: &mut Window, cx: &mut App| {
                            open(link.clone(), window, cx)
                        }) as OnLink
                    }),
                    None => crate::data::web_url(&url).map(|web| {
                        Rc::new(move |_: &mut Window, cx: &mut App| cx.open_url(&web)) as OnLink
                    }),
                };
                if let Some(open) = open {
                    links.push((start..words.len(), open));
                }
            }
        }
    }
    let mut out = selectable(ElementId::Name(id.to_owned().into()), words).highlights(highlights);
    for (range, open) in links {
        out = out.link(range, move |window, cx| open(window, cx));
    }
    out
}

fn render_inline(
    id_prefix: &str,
    text: &str,
    joint: Joint,
    on_open: &Option<OpenLinkFn>,
    pieces: &mut Option<&mut Pieces>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    if text.is_empty() {
        return div().into_any_element();
    }
    let text = inline_text(&format!("{id_prefix}:text"), text, on_open, window, cx);
    place(pieces, text, joint)
}

/// Renders `markdown` into a clean GPUI element column. With `pieces` its
/// words go on numbering the message's pieces in the panel's selection.
pub fn render_markdown(
    id_prefix: &str,
    markdown: &str,
    on_open: Option<OpenLinkFn>,
    mut pieces: Option<&mut Pieces>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let theme = Theme::of(window, cx);
    let (p, s) = (theme.palette, theme.scale);
    let blocks = parse_blocks(markdown);
    if blocks.is_empty() {
        return dr_ui::text::wrapped(markdown.to_owned()).into_any_element();
    }
    let block = Joint::Block;
    let mut col = div().flex().flex_col().gap(px(8.0)).min_w_0();
    for (idx, item) in blocks.into_iter().enumerate() {
        let block_id = format!("{id_prefix}:b{idx}");
        match item {
            Block::Heading { level, text } => {
                let (size, line) = match level {
                    1 => (s.body + 4.0, s.line_body + 5.0),
                    2 => (s.body + 2.0, s.line_body + 3.0),
                    _ => (s.body + 0.5, s.line_body + 1.0),
                };
                col = col.child(
                    div()
                        .min_w_0()
                        .pt(px(if idx == 0 { 0.0 } else { 4.0 }))
                        .font_role(Role::Structure)
                        .type_px(size, line)
                        .weight(weight::BOLD)
                        .text_color(p.ink(1).solid())
                        .child(render_inline(
                            &block_id,
                            &text,
                            block,
                            &on_open,
                            &mut pieces,
                            window,
                            cx,
                        )),
                );
            }
            Block::Paragraph(text) => {
                col = col.child(render_inline(
                    &block_id,
                    &text,
                    block,
                    &on_open,
                    &mut pieces,
                    window,
                    cx,
                ));
            }
            Block::Code { lang, code } => {
                let code = selectable(ElementId::Name(format!("{block_id}:code").into()), code);
                col = col.child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .p(px(10.0))
                        .rounded(px(radius::SM))
                        .bg(p.paper.solid())
                        .border(px(0.5))
                        .border_color(p.hairline())
                        .when(!lang.is_empty(), |el| {
                            el.child(
                                div()
                                    .font_role(Role::Code)
                                    .type_px(s.caption, s.line_caption)
                                    .text_color(p.ink(4).solid())
                                    .child(lang),
                            )
                        })
                        .child(
                            div()
                                .min_w_0()
                                .font_role(Role::Code)
                                .type_px((s.body - 1.5).max(11.5), (s.line_body - 2.0).max(16.0))
                                .text_color(p.ink(1).solid())
                                .child(place(&mut pieces, code, block)),
                        ),
                );
            }
            Block::Quote(lines) => {
                // Uses subtle wash + padding (never an inset-left vertical accent bar).
                col = col.child(
                    div()
                        .min_w_0()
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(radius::SM))
                        .bg(p.wash_subtle())
                        .text_color(p.ink(2).solid())
                        .child(render_inline(
                            &block_id,
                            &lines.join("\n"),
                            block,
                            &on_open,
                            &mut pieces,
                            window,
                            cx,
                        )),
                );
            }
            Block::Rule => {
                col = col.child(div().w_full().h(px(0.5)).my(px(4.0)).bg(p.hairline()));
            }
            Block::List { items } => {
                let mut list = div().flex().flex_col().gap(px(4.0)).min_w_0();
                for (item_idx, (marker, text)) in items.into_iter().enumerate() {
                    let item_id = format!("{block_id}:i{item_idx}");
                    let joint = if item_idx == 0 { block } else { Joint::Line };
                    list = list.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_start()
                            .gap(px(6.0))
                            .min_w_0()
                            .child(
                                div()
                                    .flex_none()
                                    .font_role(Role::Index)
                                    .text_color(p.ink(3).solid())
                                    .child(marker),
                            )
                            .child(div().flex_1().min_w_0().child(render_inline(
                                &item_id,
                                &text,
                                joint,
                                &on_open,
                                &mut pieces,
                                window,
                                cx,
                            ))),
                    );
                }
                col = col.child(list);
            }
            Block::Table { headers, rows } => {
                let mut table = div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .rounded(px(radius::SM))
                    .border(px(0.5))
                    .border_color(p.hairline())
                    .overflow_hidden();
                let mut head = div()
                    .flex()
                    .flex_row()
                    .bg(p.paper.solid())
                    .border_b(px(0.5))
                    .border_color(p.hairline());
                for (c_idx, h) in headers.iter().enumerate() {
                    let cell_id = format!("{block_id}:th{c_idx}");
                    let joint = if c_idx == 0 { block } else { Joint::Cell };
                    head = head.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .px(px(8.0))
                            .py(px(5.0))
                            .weight(weight::MEDIUM)
                            .type_px(s.caption, s.line_caption)
                            .child(render_inline(
                                &cell_id,
                                h,
                                joint,
                                &on_open,
                                &mut pieces,
                                window,
                                cx,
                            )),
                    );
                }
                table = table.child(head);
                for (r_idx, row) in rows.iter().enumerate() {
                    let mut tr = div().flex().flex_row().when(r_idx + 1 < rows.len(), |el| {
                        el.border_b(px(0.5)).border_color(p.hairline())
                    });
                    for (c_idx, cell) in row.iter().enumerate() {
                        let cell_id = format!("{block_id}:r{r_idx}c{c_idx}");
                        let joint = if c_idx == 0 { Joint::Line } else { Joint::Cell };
                        tr = tr.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .px(px(8.0))
                                .py(px(5.0))
                                .type_px(s.caption, s.line_caption)
                                .child(render_inline(
                                    &cell_id,
                                    cell,
                                    joint,
                                    &on_open,
                                    &mut pieces,
                                    window,
                                    cx,
                                )),
                        );
                    }
                    table = table.child(tr);
                }
                col = col.child(table);
            }
        }
    }
    col.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_drifting_deep_links() {
        let key = |url: &str| parse_drifting_link(url).unwrap().key();
        assert_eq!(key("drifting:entry/abc"), "entry:abc");
        assert_eq!(key("drifting://entry/abc/mod-prose"), "entry:abc/mod-prose");
        assert_eq!(key("drifting:material/m1"), "material:m1");
        assert_eq!(key("drifting:template/tpl-chapter"), "template:tpl-chapter");
        assert_eq!(key("drifting:book-view/tv-1"), "book-view:tv-1");
        assert_eq!(key("drifting:comment/c1"), "comment:c1");
        assert!(parse_drifting_link("drifting:comment/c1/x").is_none());
        assert!(parse_drifting_link("https://example.com").is_none());
        assert!(parse_drifting_link("drifting:unknown/x").is_none());
        assert_eq!(
            parse_drifting_link("drifting:entry/abc").unwrap().blocks,
            None
        );
    }

    /// 2026-12-17: a link names paragraphs of a prose module by the block
    /// ids `prose.read` gives: one, or the first and last of a range.
    #[test]
    fn parses_paragraph_links_by_block_id() {
        let block = |s: &str| BlockId::parse(s).unwrap();
        let one = parse_drifting_link("drifting:entry/abc/mod-prose#12@3").unwrap();
        assert_eq!(one.key(), "entry:abc/mod-prose#12@3..12@3");
        assert_eq!(one.blocks, Some((block("12@3"), block("12@3"))));
        let range = parse_drifting_link("drifting:entry/abc/mod-prose#12@3..15@3").unwrap();
        assert_eq!(range.blocks, Some((block("12@3"), block("15@3"))));
        // Only a module's paragraphs have an address.
        assert!(parse_drifting_link("drifting:entry/abc#12@3").is_none());
        assert!(parse_drifting_link("drifting:material/m1#12@3").is_none());
        assert!(parse_drifting_link("drifting:entry/abc/mod-prose#").is_none());
        // The Markdown around it reads the whole address as the link's.
        let segs = parse_inline("See [the storm](drifting:entry/abc/mod-prose#12@3..15@3).");
        assert!(segs.iter().any(|s| matches!(
            s,
            InlineSegment::Link { url, .. } if url == "drifting:entry/abc/mod-prose#12@3..15@3"
        )));
    }

    #[test]
    fn links_become_their_words() {
        assert_eq!(
            without_links(
                "- [Lin](drifting:entry/a) of [web](https://e.com), [the ship](drifting:material/m)."
            ),
            "- Lin of [web](https://e.com), the ship."
        );
        assert_eq!(without_links("no links [here]"), "no links [here]");
    }

    #[test]
    fn a_first_line_reads_without_its_marks() {
        for (text, line) in [
            ("## 第一章\n\n缺 **一句** 话\n\n正文", "缺 一句 话"),
            ("## **第一章** 缺什么", "第一章 缺什么"),
            ("\n---\n\n- `码` 在这\n- 二", "码 在这"),
            ("> *引* 文", "引 文"),
            ("| 一 | 二 |\n| --- | --- |\n| 三 | 四 |", "一 二"),
            ("看 [山](drifting://entry/1) 去", "看 山 去"),
            ("", ""),
        ] {
            assert_eq!(first_line(text), line, "{text}");
        }
    }

    #[test]
    fn collects_the_links_of_a_reply_in_reading_order() {
        let md = "See [Lin](drifting:entry/lin).\n\n- [the map](drifting:material/m1)\n\n> [his note](drifting:comment/c1)\n\n| [web](https://example.com) | [storm](drifting:entry/ch1/body#1@2) |\n|---|---|\n| a | b |\n\n```\n[no](drifting:entry/x)\n```\n";
        let found: Vec<(String, String)> = links(md)
            .into_iter()
            .map(|(words, link)| (words, link.key()))
            .collect();
        let expect = [
            ("Lin", "entry:lin"),
            ("the map", "material:m1"),
            ("his note", "comment:c1"),
            ("storm", "entry:ch1/body#1@2..1@2"),
        ];
        assert_eq!(found.len(), expect.len());
        for ((words, key), (w, k)) in found.iter().zip(expect) {
            assert_eq!((words.as_str(), key.as_str()), (w, k));
        }
    }

    #[test]
    fn parses_markdown_blocks_and_inline_spans() {
        let md = "# Title\n\nSome **bold** and `code` with [Chapter](drifting:entry/ch1).\n\n- one\n- two\n\n| A | B |\n|---|---|\n| 1 | 2 |\n";
        let blocks = parse_blocks(md);
        assert!(matches!(blocks[0], Block::Heading { level: 1, .. }));
        assert!(matches!(blocks[1], Block::Paragraph(_)));
        assert!(matches!(blocks[2], Block::List { .. }));
        assert!(matches!(blocks[3], Block::Table { .. }));
        let segs = parse_inline("See [Chapter](drifting:entry/ch1) and **bold**");
        assert!(segs.iter().any(|s| matches!(s, InlineSegment::Link { .. })));
    }
}
