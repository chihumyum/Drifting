//! Every way to style text, in one list (the author, 2026-12-27: 「以后所有调节
//! 文本样式的选项都用全集，不要出现这种乱七八糟、不对齐的情况」).
//!
//! The selection bar, the slash menu, a phone's row over the keyboard and a
//! comment's own bar, menu and row all offer [`Format::PARAGRAPHS`] and
//! [`Format::WORDS`], in this order and by the same names and icons. A
//! format is added here and nowhere else. Only what a comment has no way to
//! keep is left out of a comment's ([`Format::in_comment`]).
//!
//! What the slash menu puts in the text rather than does to it is an
//! [`Insert`].

use dr_ui::sand::Icon;
use gpui::SharedString;
use gpui_prose::ProseDoc;
use gpui_prose::schema::{block, inline};
use gpui_prose::text::{BlockKind, Line, ORIGIN_USER};
use loro::LoroValue;

use super::AssistProfile;
use crate::file_host::EditorFileStrings;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    // Of whole paragraphs.
    Body,
    H1,
    H2,
    H3,
    Quote,
    /// 居中 and 右对齐 (2026-12-17 作者定): any paragraph's but a code
    /// block's. A paragraph that has the one chosen goes back to the left.
    Center,
    Right,
    Bullet,
    Ordered,
    Task,
    CodeBlock,
    Callout,
    // Of words.
    Bold,
    Italic,
    Underline,
    Strike,
    Code,
    Highlight,
}

impl Format {
    /// What a whole paragraph can be, in groups.
    pub const PARAGRAPHS: [&'static [Format]; 4] = [
        &[
            Format::Body,
            Format::H1,
            Format::H2,
            Format::H3,
            Format::Quote,
        ],
        &[Format::Center, Format::Right],
        &[Format::Bullet, Format::Ordered, Format::Task],
        &[Format::CodeBlock, Format::Callout],
    ];

    /// What words can be.
    pub const WORDS: [Format; 6] = [
        Format::Bold,
        Format::Italic,
        Format::Underline,
        Format::Strike,
        Format::Code,
        Format::Highlight,
    ];

    /// [`Self::PARAGRAPHS`] as `profile`'s text has them.
    pub(super) fn paragraphs(profile: AssistProfile) -> impl Iterator<Item = Vec<Format>> {
        Self::PARAGRAPHS
            .iter()
            .map(move |group| {
                let has = |f: &Format| profile == AssistProfile::Full || f.in_comment();
                group.iter().copied().filter(has).collect::<Vec<_>>()
            })
            .filter(|group| !group.is_empty())
    }

    /// Whether a comment can keep it (`dr_model`'s `RichBlockStyle` and
    /// `RichMarks`).
    pub fn in_comment(self) -> bool {
        self.of_words()
            || matches!(
                self,
                Format::Body | Format::Quote | Format::Bullet | Format::Ordered | Format::Task
            )
    }

    pub fn of_words(self) -> bool {
        self.mark().is_some()
    }

    /// Which group it is in, wherever formats stand in a row: a line goes
    /// between two of different ones.
    pub fn group(self) -> usize {
        let of_paragraph = Self::PARAGRAPHS.iter().position(|g| g.contains(&self));
        of_paragraph.unwrap_or(Self::PARAGRAPHS.len())
    }

    /// Its name in ids and selectors.
    pub fn id(self) -> &'static str {
        match self {
            Format::Body => "body",
            Format::H1 => "h1",
            Format::H2 => "h2",
            Format::H3 => "h3",
            Format::Quote => "quote",
            Format::Center => "center",
            Format::Right => "right",
            Format::Bullet => "bullet",
            Format::Ordered => "ordered",
            Format::Task => "task",
            Format::CodeBlock => "code-block",
            Format::Callout => "callout",
            Format::Bold => "bold",
            Format::Italic => "italic",
            Format::Underline => "underline",
            Format::Strike => "strike",
            Format::Code => "code",
            Format::Highlight => "highlight",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Format::Body => Icon::FmtParagraph,
            Format::H1 => Icon::FmtH1,
            Format::H2 => Icon::FmtH2,
            Format::H3 => Icon::FmtH3,
            Format::Quote => Icon::FmtQuote,
            Format::Center => Icon::AlignCenter,
            Format::Right => Icon::AlignRight,
            Format::Bullet => Icon::ListBullet,
            Format::Ordered => Icon::ListOrdered,
            Format::Task => Icon::Checklist,
            Format::CodeBlock => Icon::CodeBlock,
            Format::Callout => Icon::StickyNote,
            Format::Bold => Icon::FmtBold,
            Format::Italic => Icon::FmtItalic,
            Format::Underline => Icon::FmtUnderline,
            Format::Strike => Icon::FmtStrike,
            Format::Code => Icon::Code,
            Format::Highlight => Icon::Highlight,
        }
    }

    pub fn label(self, s: &EditorFileStrings) -> SharedString {
        match self {
            Format::Body => &s.fmt_body,
            Format::H1 => &s.fmt_h1,
            Format::H2 => &s.fmt_h2,
            Format::H3 => &s.fmt_h3,
            Format::Quote => &s.fmt_quote,
            Format::Center => &s.slash_align_center,
            Format::Right => &s.slash_align_right,
            Format::Bullet => &s.slash_bullet_list,
            Format::Ordered => &s.slash_ordered_list,
            Format::Task => &s.slash_task_list,
            Format::CodeBlock => &s.slash_code_block,
            Format::Callout => &s.slash_callout,
            Format::Bold => &s.fmt_bold,
            Format::Italic => &s.fmt_italic,
            Format::Underline => &s.fmt_underline,
            Format::Strike => &s.fmt_strike,
            Format::Code => &s.fmt_inline_code,
            Format::Highlight => &s.fmt_highlight,
        }
        .clone()
    }

    /// What else finds it in the slash menu, by its beginning.
    pub(super) fn words(self) -> &'static [&'static str] {
        match self {
            Format::Body => &["正文", "body", "text", "paragraph", "p"],
            Format::H1 => &["一级标题", "标题", "h1", "#"],
            Format::H2 => &["二级标题", "标题", "h2", "##"],
            Format::H3 => &["三级标题", "标题", "h3", "###"],
            Format::Quote => &["引用", "quote", ">"],
            Format::Center => &["居中", "center", "centre", "align", "对齐"],
            Format::Right => &["右对齐", "right", "align", "对齐"],
            Format::Bullet => &["无序列表", "列表", "bullet", "list", "ul", "-"],
            Format::Ordered => &["有序列表", "列表", "ordered", "numbered", "ol", "1."],
            Format::Task => &["待办清单", "清单", "task", "todo", "checklist", "[]"],
            Format::CodeBlock => &["代码块", "code", "```"],
            Format::Callout => &["提示块", "callout", "note", "tip"],
            Format::Bold => &["粗体", "加粗", "bold", "strong", "**"],
            Format::Italic => &["斜体", "italic", "emphasis", "*"],
            Format::Underline => &["下划线", "underline", "__"],
            Format::Strike => &["删除线", "strike", "strikethrough", "~~"],
            Format::Code => &[
                "行内代码",
                "代码",
                "inline code",
                "inline-code",
                "inline",
                "code",
                "`",
            ],
            Format::Highlight => &["高亮", "highlight", "mark", "=="],
        }
    }

    /// The key that does it, where there is one.
    pub(super) fn shortcut(self) -> Option<&'static str> {
        let (mac, other) = match self {
            Format::Body => ("⌘0", "Ctrl+0"),
            Format::H1 => ("⌘1", "Ctrl+1"),
            Format::H2 => ("⌘2", "Ctrl+2"),
            Format::H3 => ("⌘3", "Ctrl+3"),
            Format::Bold => ("⌘B", "Ctrl+B"),
            Format::Italic => ("⌘I", "Ctrl+I"),
            Format::Underline => ("⌘U", "Ctrl+U"),
            Format::Strike => ("⇧⌘X", "Ctrl+Shift+X"),
            _ => return None,
        };
        Some(if cfg!(target_vendor = "apple") {
            mac
        } else {
            other
        })
    }

    /// The mark it is on words, and its value.
    pub(super) fn mark(self) -> Option<(&'static str, LoroValue)> {
        let on = LoroValue::Bool(true);
        Some(match self {
            Format::Bold => (inline::BOLD, on),
            Format::Italic => (inline::ITALIC, on),
            Format::Underline => (inline::UNDERLINE, on),
            Format::Strike => (inline::STRIKE, on),
            Format::Code => (inline::CODE, on),
            Format::Highlight => (crate::highlight::KEY, crate::highlight::value()),
            _ => return None,
        })
    }

    pub(super) fn heading(self) -> Option<BlockKind> {
        match self {
            Format::H1 => Some(BlockKind::H1),
            Format::H2 => Some(BlockKind::H2),
            Format::H3 => Some(BlockKind::H3),
            _ => None,
        }
    }

    /// The attribute it is on a paragraph, and its value.
    fn attribute(self) -> Option<(&'static str, LoroValue)> {
        Some(match self {
            Format::Quote => (block::QUOTE, LoroValue::Bool(true)),
            Format::Center => (block::ALIGN, "center".into()),
            Format::Right => (block::ALIGN, "right".into()),
            Format::Bullet => (block::LIST, "bullet".into()),
            Format::Ordered => (block::LIST, "ordered".into()),
            Format::Task => (block::LIST, "task".into()),
            Format::CodeBlock => (block::CODE_BLOCK, "".into()),
            // The 0.1 note had one kind of callout (imported as `note`).
            Format::Callout => (block::CALLOUT, "note".into()),
            _ => return None,
        })
    }

    pub(super) fn aligns(self) -> bool {
        matches!(self, Format::Center | Format::Right)
    }

    /// Whether paragraph `line` is this.
    pub(super) fn is_on(self, line: &Line) -> bool {
        let has = |key: &str| line.block.get(key).is_some();
        if let Some(kind) = self.heading() {
            return line.kind == kind;
        }
        match self {
            Format::Body => {
                line.kind == BlockKind::Body
                    && ![
                        block::QUOTE,
                        block::LIST,
                        block::CODE_BLOCK,
                        block::CALLOUT,
                        block::RULE,
                    ]
                    .into_iter()
                    .any(has)
            }
            // Whatever language it is in, whichever kind it is.
            Format::CodeBlock => has(block::CODE_BLOCK),
            Format::Callout => has(block::CALLOUT),
            _ => self
                .attribute()
                .is_some_and(|(key, value)| line.block.get(key) == Some(&value)),
        }
    }

    /// Makes paragraph `ix` this, or (`on` false) no longer this.
    pub(super) fn put(self, doc: &mut ProseDoc, ix: usize, on: bool) {
        if self.aligns() && doc.line(ix).block.get(block::CODE_BLOCK).is_some() {
            return;
        }
        let clear = |doc: &mut ProseDoc, keys: &[&str]| {
            for key in keys {
                doc.set_block_attr(ix, key, None, ORIGIN_USER);
            }
        };
        if self == Format::Body {
            doc.set_kind(ix, BlockKind::Body, ORIGIN_USER);
            clear(
                doc,
                &[
                    block::QUOTE,
                    block::LIST,
                    block::LIST_LEVEL,
                    block::CHECKED,
                    block::TODO,
                    block::CODE_BLOCK,
                    block::CALLOUT,
                ],
            );
        } else if let Some(kind) = self.heading() {
            let kind = if on { kind } else { BlockKind::Body };
            doc.set_kind(ix, kind, ORIGIN_USER);
        } else if let Some((key, value)) = self.attribute() {
            doc.set_block_attr(ix, key, on.then_some(value), ORIGIN_USER);
            if key == block::LIST && !on {
                clear(doc, &[block::LIST_LEVEL, block::CHECKED]);
            } else if key == block::LIST && self != Format::Task {
                clear(doc, &[block::CHECKED]);
            }
        }
    }
}

/// What the slash menu puts where the caret is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Insert {
    Rule,
    Table,
    /// 图片或 PDF…
    File,
}

impl Insert {
    pub const ALL: [Insert; 3] = [Insert::Rule, Insert::Table, Insert::File];

    pub fn icon(self) -> Icon {
        match self {
            Insert::Rule => Icon::Minus,
            Insert::Table => Icon::Table,
            Insert::File => Icon::Image,
        }
    }

    pub fn label(self, s: &EditorFileStrings) -> SharedString {
        match self {
            Insert::Rule => &s.slash_rule,
            Insert::Table => &s.slash_table,
            Insert::File => &s.slash_image_or_pdf,
        }
        .clone()
    }

    pub(super) fn words(self) -> &'static [&'static str] {
        match self {
            Insert::Rule => &["分隔线", "rule", "hr", "---", "divider"],
            Insert::Table => &["表格", "table", "grid"],
            Insert::File => &["图片", "文件", "素材", "material", "image", "pdf", "file"],
        }
    }
}

/// Whether what was typed after the slash finds a row called `label`:
/// Chinese `words` by any part of them, others by their beginning.
pub(super) fn found(label: &str, words: &[&str], query: &str) -> bool {
    let q = query.to_lowercase();
    label.to_lowercase().contains(&q)
        || words
            .iter()
            .any(|w| w.starts_with(&q) || (!w.is_ascii() && w.contains(&q)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_format_is_offered_once() {
        let mut all: Vec<Format> = Format::PARAGRAPHS.concat();
        all.extend(Format::WORDS);
        let ids: std::collections::HashSet<_> = all.iter().map(|f| f.id()).collect();
        assert_eq!((all.len(), ids.len()), (18, 18));
        assert!(Format::WORDS.iter().all(|f| f.of_words()));
        let paragraphs = Format::PARAGRAPHS.concat();
        assert!(!paragraphs.iter().any(|f| f.of_words()));
        // No two buttons of a bar, which has no words beside them, look alike.
        let icons: std::collections::HashSet<_> =
            all.iter().map(|f| format!("{:?}", f.icon())).collect();
        assert_eq!(icons.len(), all.len());
    }

    #[test]
    fn a_row_is_found_by_its_name_or_what_else_it_is_called() {
        let s = EditorFileStrings::default();
        let finds = |f: Format, q: &str| found(&f.label(&s), f.words(), q);
        assert!(finds(Format::Bold, "粗") && finds(Format::Bold, "bo"));
        assert!(finds(Format::H2, "h2") && !finds(Format::H1, "h2"));
        assert!(finds(Format::H1, "一") && !finds(Format::H2, "一"));
        assert!(
            [Format::H1, Format::H2, Format::H3]
                .iter()
                .all(|f| finds(*f, "标题"))
        );
        assert!(finds(Format::Quote, "quo"));
        assert!(!finds(Format::Bold, "old"), "by a word's beginning only");
    }
}
