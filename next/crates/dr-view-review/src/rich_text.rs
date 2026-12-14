//! Conversion from persisted [`dr_model::v3::RichText`] to [`dr_ui::rich_text::RichDoc`]
//! for read-only comment rendering across Review and Material surfaces.

use dr_model::v3::{RichListKind, RichText};
use dr_ui::fonts::Role;
use dr_ui::rich_text::{
    BlockStyle, ListKind, RichDoc, RichParagraph, RichSpan, RichTextView, SpanStyle,
};

/// Builds a read-only [`RichTextView`] styled with the workspace's Entry Prose
/// typography (`font_family`, `body_size`, `body_line_height`, and
/// `paragraph_spacing`) from [`dr_editor::resolved_prose_style`].
pub fn comment_rich_text(
    id: impl Into<gpui::ElementId>,
    doc: RichDoc,
    theme: &dr_ui::Theme,
    cx: &gpui::App,
) -> RichTextView {
    let (style, _, _) = dr_editor::resolved_prose_style(theme, cx);
    dr_ui::rich_text::rich_text(id, doc)
        .font_role(Role::Prose)
        .font_family(style.font_family)
        .text_size(style.body_size)
        .line_height(gpui::relative(style.body_line_height))
        .paragraph_spacing(style.paragraph_spacing)
}

/// Converts a model [`RichText`] into a render-ready [`RichDoc`], mapping
/// paragraph block styles, list kinds/nesting/check states, indentation, inline
/// formatting marks, highlights, web URLs, and clickable entity links.
pub fn to_ui_rich_doc(rich: &RichText) -> RichDoc {
    let paragraphs = rich
        .blocks
        .iter()
        .map(|block| {
            let style = BlockStyle {
                quote: block.style.quote,
                list: block.style.list.map(|kind| match kind {
                    RichListKind::Bullet => ListKind::Bullet,
                    RichListKind::Ordered => ListKind::Ordered,
                    RichListKind::Task => ListKind::Task,
                }),
                list_level: block.style.list_level,
                checked: block.style.checked,
                indent: block.style.indent,
            };
            let spans = block
                .runs
                .iter()
                .filter(|run| !run.text.is_empty())
                .map(|run| {
                    let marks = &run.marks;
                    RichSpan::new(
                        run.text.clone(),
                        SpanStyle {
                            bold: marks.bold,
                            italic: marks.italic,
                            underline: marks.underline,
                            strike: marks.strike,
                            code: marks.code,
                            highlight: marks.highlight.clone().map(Into::into),
                            link: marks
                                .link
                                .as_deref()
                                .filter(|url| !url.is_empty())
                                .map(|url| url.to_owned().into()),
                            entity: marks
                                .entity
                                .as_deref()
                                .filter(|id| !id.is_empty())
                                .map(|id| id.to_owned().into()),
                        },
                    )
                })
                .collect();
            RichParagraph::new(style, spans)
        })
        .collect();
    RichDoc { paragraphs }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dr_model::v3::{RichBlock, RichBlockStyle, RichMarks, RichRun};

    #[test]
    fn maps_blocks_lists_marks_and_drops_empty_runs() {
        let rich = RichText {
            blocks: vec![
                RichBlock {
                    style: RichBlockStyle {
                        quote: true,
                        indent: 2,
                        ..Default::default()
                    },
                    runs: vec![
                        RichRun {
                            text: String::new(),
                            marks: RichMarks {
                                bold: true,
                                ..Default::default()
                            },
                        },
                        RichRun {
                            text: "重点".into(),
                            marks: RichMarks {
                                bold: true,
                                italic: true,
                                underline: true,
                                strike: true,
                                code: true,
                                highlight: Some("yellow".into()),
                                link: Some("https://drifting.cc".into()),
                                entity: Some("e-1".into()),
                                entity_manual: true,
                            },
                        },
                    ],
                },
                RichBlock {
                    style: RichBlockStyle {
                        list: Some(RichListKind::Bullet),
                        list_level: 1,
                        ..Default::default()
                    },
                    runs: vec![RichRun {
                        text: "条目".into(),
                        marks: RichMarks::default(),
                    }],
                },
                RichBlock {
                    style: RichBlockStyle {
                        list: Some(RichListKind::Ordered),
                        ..Default::default()
                    },
                    runs: vec![],
                },
                RichBlock {
                    style: RichBlockStyle {
                        list: Some(RichListKind::Task),
                        checked: true,
                        ..Default::default()
                    },
                    runs: vec![RichRun {
                        text: "完成".into(),
                        marks: RichMarks {
                            entity: Some(String::new()),
                            ..Default::default()
                        },
                    }],
                },
            ],
        };

        let doc = to_ui_rich_doc(&rich);
        assert_eq!(doc.paragraphs.len(), 4);

        let p0 = &doc.paragraphs[0];
        assert!(p0.style.quote);
        assert_eq!(p0.style.indent, 2);
        assert_eq!(p0.spans.len(), 1);
        assert_eq!(p0.spans[0].text.as_ref(), "重点");
        assert!(p0.spans[0].style.bold);
        assert!(p0.spans[0].style.italic);
        assert!(p0.spans[0].style.underline);
        assert!(p0.spans[0].style.strike);
        assert!(p0.spans[0].style.code);
        assert_eq!(p0.spans[0].style.highlight.as_deref(), Some("yellow"));
        assert_eq!(
            p0.spans[0].style.link.as_deref(),
            Some("https://drifting.cc")
        );
        assert_eq!(p0.spans[0].style.entity.as_deref(), Some("e-1"));

        assert_eq!(doc.paragraphs[1].style.list, Some(ListKind::Bullet));
        assert_eq!(doc.paragraphs[1].style.list_level, 1);

        assert_eq!(doc.paragraphs[2].style.list, Some(ListKind::Ordered));
        assert!(doc.paragraphs[2].spans.is_empty());

        assert_eq!(doc.paragraphs[3].style.list, Some(ListKind::Task));
        assert!(doc.paragraphs[3].style.checked);
        assert_eq!(doc.paragraphs[3].spans[0].style.entity, None);
    }
}
