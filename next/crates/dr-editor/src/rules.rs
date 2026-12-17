//! Markdown input rules: what typed Markdown turns into.
//!
//! The rules of the 0.1 client (Tiptap's StarterKit plus Drifting's
//! `inline-markdown-rules.ts`), kept:
//!
//! - `**bold**` / `__bold__`, `*italic*` / `_italic_`, `~~strike~~` become
//!   the mark when the closing marker is typed; the markers go away and
//!   typing continues without the mark.
//! - The marked text may not start or end with a space, and does not contain
//!   the marker's character.
//! - **Chinese and Japanese prose has no spaces**, so a marker may follow any
//!   character: `他把**吸铁石**拍在桌上` and `“**吸铁石。**”` work. A single
//!   `*` or `_` (and `__`) still needs a non-word character (not an ASCII
//!   letter, digit or `_`) or a space before it, so `snake_case`, `a*b*c`
//!   and English words stay literal; `**` and `~~` may follow anything but
//!   their own character.
//! - `# `, `## `, `### ` at the start of a paragraph make it H1, H2, H3;
//!   `> ` makes it a quote.
//!
//! gpui-prose applies the result as its own undo step, so Undo right after
//! brings the literal Markdown back.

use gpui_prose::schema::{block, inline};
use gpui_prose::{InputRule, Typed};
use loro::LoroValue;

/// Inline markers, longest first so `**` is tried before `*`.
const INLINE: &[(&str, &str)] = &[
    ("**", inline::BOLD),
    ("__", inline::BOLD),
    ("~~", inline::STRIKE),
    ("*", inline::ITALIC),
    ("_", inline::ITALIC),
];

/// What `typed` turns into, if anything.
pub fn markdown_rule(typed: &Typed<'_>) -> Option<InputRule> {
    block_rule(typed)
        .or_else(|| inline_rule(typed))
        .or_else(|| url_rule(typed))
}

/// What `typed` turns into inside a comment editor: quote (`> `), inline
/// formatting (`**`/`__`, `*`/`_`, `~~`, `==`, `` ` ``), and URL autolinking.
/// Headings (`#`/`##`/`###`), horizontal rules (`--- `), and fenced code
/// blocks (```` ``` ````) stay literal.
pub fn comment_rule(typed: &Typed<'_>) -> Option<InputRule> {
    quote_rule(typed)
        .or_else(|| inline_rule(typed))
        .or_else(|| highlight_rule(typed))
        .or_else(|| inline_code_rule(typed))
        .or_else(|| url_rule(typed))
}

fn quote_rule(typed: &Typed<'_>) -> Option<InputRule> {
    if !typed.typed.ends_with(' ') || typed.before != "> " {
        return None;
    }
    Some(InputRule::Block {
        prefix: 0..2,
        key: block::QUOTE,
        value: LoroValue::Bool(true),
    })
}

fn block_rule(typed: &Typed<'_>) -> Option<InputRule> {
    if !typed.typed.ends_with(' ') {
        return None;
    }
    let (key, value, level) = match typed.before {
        "# " => (block::HEADING, LoroValue::I64(1), Some(1)),
        "## " => (block::HEADING, LoroValue::I64(2), Some(2)),
        "### " => (block::HEADING, LoroValue::I64(3), Some(3)),
        "> " => (block::QUOTE, LoroValue::Bool(true), None),
        "--- " | "___ " | "*** " => (block::RULE, LoroValue::Bool(true), None),
        _ => return None,
    };
    if level.is_some() && typed.kind.level() == level {
        return None;
    }
    let len = typed.before.chars().count();
    Some(InputRule::Block {
        prefix: 0..len,
        key,
        value,
    })
}

/// Auto-links `http://...` / `https://...` when the author finishes typing a
/// URL with a space or tab. Leaves the URL characters untouched (empty `open`
/// and `close` ranges) and marks the trimmed URL span with `inline::LINK`.
fn url_rule(typed: &Typed<'_>) -> Option<InputRule> {
    if !typed.typed.ends_with(' ') && !typed.typed.ends_with('\t') {
        return None;
    }
    let chars: Vec<char> = typed.before.chars().collect();
    if chars.len() < 10 {
        return None;
    }
    // Exclude the trailing space/tab that triggered the rule.
    let raw_end = chars.len() - 1;
    let start = chars[..raw_end]
        .iter()
        .rposition(|c| c.is_whitespace())
        .map_or(0, |i| i + 1);
    let word: String = chars[start..raw_end].iter().collect();
    let url = web_url(&word)?;
    let end = start + url.chars().count();
    Some(InputRule::Mark {
        open: start..start,
        inner: start..end,
        close: end..end,
        key: inline::LINK.to_owned(),
        value: LoroValue::String(url.into()),
    })
}

/// Punctuation a web address written in prose does not end in.
fn trails_url(c: char) -> bool {
    matches!(
        c,
        '.' | ','
            | ';'
            | ':'
            | '!'
            | '?'
            | ')'
            | ']'
            | '}'
            | '>'
            | '。'
            | '，'
            | '、'
            | '；'
            | '：'
            | '！'
            | '？'
            | '）'
            | '】'
            | '》'
            | '」'
            | '』'
    )
}

/// The web address `word` (no whitespace) is, its trailing punctuation left
/// off: `http://` or `https://`, then a host with a dot in it or
/// `localhost`. `None` when it is not one.
fn web_url(word: &str) -> Option<&str> {
    let url = word.trim_end_matches(trails_url);
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty()
        || (!host.contains('.')
            && !host.eq_ignore_ascii_case("localhost")
            && !host.starts_with("localhost:"))
    {
        return None;
    }
    Some(url)
}

/// The web address pasted `text` is, taken whole (spaces and line breaks
/// around it aside): the typed-address rule's address with nothing before
/// or after it, not even trailing punctuation. `None` for anything else.
pub(crate) fn pasted_url(text: &str) -> Option<&str> {
    let text = text.trim();
    if text.chars().any(char::is_whitespace) {
        return None;
    }
    web_url(text).filter(|url| url.len() == text.len())
}

/// `==text==`: highlight mark (with the same CJK freedom as `**`: the marker
/// may follow any character but `=`).
pub fn highlight_rule(typed: &Typed<'_>) -> Option<InputRule> {
    if !typed.typed.ends_with('=') {
        return None;
    }
    let chars: Vec<char> = typed.before.chars().collect();
    if !chars.ends_with(&['=', '=']) {
        return None;
    }
    let close = chars.len() - 2..chars.len();
    let k = chars[..close.start].iter().rposition(|&x| x == '=')?;
    if k == 0 || chars[k - 1] != '=' {
        return None;
    }
    let (open, inner) = (k - 1..k + 1, k + 1..close.start);
    if inner.is_empty() {
        return None;
    }
    let (first, last) = (chars[inner.start], chars[inner.end - 1]);
    if first.is_whitespace() || last.is_whitespace() {
        return None;
    }
    if open.start > 0 && chars[open.start - 1] == '=' {
        return None;
    }
    Some(InputRule::Mark {
        open,
        inner,
        close,
        key: inline::HIGHLIGHT.to_owned(),
        value: crate::highlight::value(),
    })
}

/// `` `code` ``: inline code mark (with CJK freedom: may follow any character
/// except `` ` ``).
pub fn inline_code_rule(typed: &Typed<'_>) -> Option<InputRule> {
    if !typed.typed.ends_with('`') {
        return None;
    }
    let chars: Vec<char> = typed.before.chars().collect();
    if !chars.ends_with(&['`']) {
        return None;
    }
    let close = chars.len() - 1..chars.len();
    let k = chars[..close.start].iter().rposition(|&x| x == '`')?;
    if k > 0 && chars[k - 1] == '`' {
        return None;
    }
    let (open, inner) = (k..k + 1, k + 1..close.start);
    if inner.is_empty() {
        return None;
    }
    let (first, last) = (chars[inner.start], chars[inner.end - 1]);
    if first.is_whitespace() || last.is_whitespace() {
        return None;
    }
    Some(InputRule::Mark {
        open,
        inner,
        close,
        key: inline::CODE.to_owned(),
        value: LoroValue::Bool(true),
    })
}

/// ```` ``` ```` or ```` ```lang ```` followed by space at the start of a
/// paragraph: turns the paragraph into a code block.
pub fn note_block_rule(typed: &Typed<'_>) -> Option<InputRule> {
    if !typed.typed.ends_with(' ') || !typed.before.starts_with("```") {
        return None;
    }
    let lang = &typed.before[3..typed.before.len() - 1];
    if lang.contains('`') || lang.chars().any(char::is_whitespace) {
        return None;
    }
    let len = typed.before.chars().count();
    Some(InputRule::Block {
        prefix: 0..len,
        key: block::CODE_BLOCK,
        value: LoroValue::String(lang.into()),
    })
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn inline_rule(typed: &Typed<'_>) -> Option<InputRule> {
    let chars: Vec<char> = typed.before.chars().collect();
    let last_typed = typed.typed.chars().last()?;
    for (marker, key) in INLINE {
        let m: Vec<char> = marker.chars().collect();
        let c = m[0];
        if last_typed != c || !chars.ends_with(&m) {
            continue;
        }
        let close = chars.len() - m.len()..chars.len();
        // The nearest marker character before the closing marker ends the
        // opening one (the marked text has none of it).
        let Some(k) = chars[..close.start].iter().rposition(|&x| x == c) else {
            continue;
        };
        let inner = k + 1..close.start;
        if inner.is_empty() || k + 1 < m.len() {
            continue;
        }
        let open = k + 1 - m.len()..k + 1;
        if chars[open.clone()] != m[..] {
            continue;
        }
        let (first, last) = (chars[inner.start], chars[inner.end - 1]);
        if first.is_whitespace() || last.is_whitespace() {
            continue;
        }
        if let Some(&prev) = open.start.checked_sub(1).map(|i| &chars[i]) {
            let ok = prev.is_whitespace()
                || (prev != c && (m.len() == 2 && *marker != "__" || !is_word(prev)));
            if !ok {
                continue;
            }
        }
        return Some(InputRule::Mark {
            open,
            inner,
            close,
            key: (*key).to_owned(),
            value: LoroValue::Bool(true),
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_prose::text::BlockKind;

    #[test]
    fn double_equals_highlight_in_a_note() {
        let rule = |before: &str| {
            highlight_rule(&Typed {
                before,
                typed: "=",
                kind: BlockKind::Body,
            })
        };
        match rule("他==吸铁石==") {
            Some(InputRule::Mark {
                open, inner, close, ..
            }) => assert_eq!((open, inner, close), (1..3, 3..6, 6..8)),
            other => panic!("{other:?}"),
        }
        assert_eq!(rule("==  =="), None, "spaces inside");
        assert_eq!(rule("===="), None, "nothing inside");
        assert_eq!(rule("a == b"), None);
    }

    fn rule(before: &str) -> Option<InputRule> {
        let typed = &before[before.char_indices().last().map_or(0, |(i, _)| i)..];
        markdown_rule(&Typed {
            before,
            typed,
            kind: BlockKind::Body,
        })
    }

    /// The text after the rule: markers gone, the marked part in brackets.
    fn applied(before: &str) -> Option<(String, String)> {
        match rule(before)? {
            InputRule::Mark {
                open,
                inner,
                close,
                key,
                ..
            } => {
                let chars: Vec<char> = before.chars().collect();
                let s = |r: std::ops::Range<usize>| chars[r].iter().collect::<String>();
                Some((
                    format!(
                        "{}[{}]{}",
                        s(0..open.start),
                        s(inner),
                        s(close.end..chars.len())
                    ),
                    key,
                ))
            }
            InputRule::Block { .. } => None,
        }
    }

    #[test]
    fn bold_after_a_chinese_character() {
        assert_eq!(
            applied("他把**吸铁石**"),
            Some(("他把[吸铁石]".into(), "bold".into()))
        );
        assert_eq!(
            applied("“**吸铁石。**"),
            Some(("“[吸铁石。]".into(), "bold".into()))
        );
        assert_eq!(applied("**开头**"), Some(("[开头]".into(), "bold".into())));
        assert_eq!(applied("a **b**"), Some(("a [b]".into(), "bold".into())));
        assert_eq!(applied("x**y**"), Some(("x[y]".into(), "bold".into())));
    }

    #[test]
    fn italic_and_strike() {
        assert_eq!(
            applied("他*轻声*"),
            Some(("他[轻声]".into(), "italic".into()))
        );
        assert_eq!(
            applied("说~~错了~~"),
            Some(("说[错了]".into(), "strike".into()))
        );
        assert_eq!(applied("_斜_"), Some(("[斜]".into(), "italic".into())));
        assert_eq!(applied("中__粗__"), Some(("中[粗]".into(), "bold".into())));
    }

    #[test]
    fn english_words_and_spaces_stay_literal() {
        assert_eq!(applied("snake_case_"), None);
        assert_eq!(applied("a*b*"), None);
        assert_eq!(applied("a__b__"), None);
        assert_eq!(applied("** 空格**"), None);
        assert_eq!(applied("**空格 **"), None);
        assert_eq!(applied("****"), None);
        assert_eq!(applied("***"), None);
        // A single star closing a double one is not italic.
        assert_eq!(applied("**粗*"), None);
    }

    #[test]
    fn headings_and_quotes_at_the_paragraph_start() {
        for (before, key, value) in [
            ("# ", "heading", LoroValue::I64(1)),
            ("## ", "heading", LoroValue::I64(2)),
            ("### ", "heading", LoroValue::I64(3)),
            ("> ", "quote", LoroValue::Bool(true)),
        ] {
            assert_eq!(
                rule(before),
                Some(InputRule::Block {
                    prefix: 0..before.chars().count(),
                    key,
                    value
                }),
                "{before:?}"
            );
        }
        assert_eq!(rule("#### "), None);
        assert_eq!(rule("正文 # "), None);
        let same = markdown_rule(&Typed {
            before: "# ",
            typed: " ",
            kind: BlockKind::H1,
        });
        assert_eq!(same, None, "already an H1");
    }

    #[test]
    fn inline_code_and_fenced_code_block_shortcuts() {
        let code = |before: &str| {
            inline_code_rule(&Typed {
                before,
                typed: "`",
                kind: BlockKind::Body,
            })
        };
        match code("调用`inline_fn`") {
            Some(InputRule::Mark {
                open,
                inner,
                close,
                key,
                value,
            }) => {
                assert_eq!((open, inner, close), (2..3, 3..12, 12..13));
                assert_eq!(key, inline::CODE);
                assert_eq!(value, LoroValue::Bool(true));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(code("``"), None);
        assert_eq!(code("` a `"), None);
        assert_eq!(code("``foo`"), None);

        let fence = |before: &str| {
            note_block_rule(&Typed {
                before,
                typed: " ",
                kind: BlockKind::Body,
            })
        };
        assert_eq!(
            fence("``` "),
            Some(InputRule::Block {
                prefix: 0..4,
                key: block::CODE_BLOCK,
                value: LoroValue::String("".into()),
            })
        );
        assert_eq!(
            fence("```rust "),
            Some(InputRule::Block {
                prefix: 0..8,
                key: block::CODE_BLOCK,
                value: LoroValue::String("rust".into()),
            })
        );
    }

    #[test]
    fn horizontal_rule_and_url_autolink_rules() {
        for marker in ["--- ", "___ ", "*** "] {
            assert_eq!(
                rule(marker),
                Some(InputRule::Block {
                    prefix: 0..4,
                    key: block::RULE,
                    value: LoroValue::Bool(true),
                }),
                "{marker:?}"
            );
        }
        assert_eq!(
            rule("看 https://example.com/a。 "),
            Some(InputRule::Mark {
                open: 2..2,
                inner: 2..23,
                close: 23..23,
                key: inline::LINK.to_owned(),
                value: LoroValue::String("https://example.com/a".into()),
            })
        );
        assert_eq!(rule("https:// "), None);
    }

    /// Pasting links selected words only when the clipboard's text, taken
    /// whole, is one web address by the typed-address rule (2026-12-17).
    #[test]
    fn a_pasted_web_address_is_taken_whole() {
        assert_eq!(
            pasted_url("https://example.com/a?b=1#c"),
            Some("https://example.com/a?b=1#c")
        );
        assert_eq!(
            pasted_url("  http://localhost:3000/x\n"),
            Some("http://localhost:3000/x")
        );
        for not_one in [
            "",
            "example.com",
            "ftp://example.com",
            "https://",
            "https://intranet",
            "看 https://example.com",
            "https://example.com 和 https://example.org",
            "https://example.com/a。",
            "https://example.com.",
            "https://example.com\nhttps://example.org",
        ] {
            assert_eq!(pasted_url(not_one), None, "{not_one:?}");
        }
    }

    #[test]
    fn comment_rules_keep_quote_inline_and_url_but_reject_headings_rules_and_fences() {
        let c_rule = |before: &str| {
            let typed = &before[before.char_indices().last().map_or(0, |(i, _)| i)..];
            comment_rule(&Typed {
                before,
                typed,
                kind: BlockKind::Body,
            })
        };
        assert_eq!(
            c_rule("> "),
            Some(InputRule::Block {
                prefix: 0..2,
                key: block::QUOTE,
                value: LoroValue::Bool(true),
            })
        );
        assert!(
            matches!(c_rule("**粗体**"), Some(InputRule::Mark { ref key, .. }) if key == inline::BOLD)
        );
        assert!(
            matches!(c_rule("*斜体*"), Some(InputRule::Mark { ref key, .. }) if key == inline::ITALIC)
        );
        assert!(
            matches!(c_rule("~~删除~~"), Some(InputRule::Mark { ref key, .. }) if key == inline::STRIKE)
        );
        assert!(
            matches!(c_rule("`code`"), Some(InputRule::Mark { ref key, .. }) if key == inline::CODE)
        );
        assert!(
            matches!(c_rule("==高亮=="), Some(InputRule::Mark { ref key, .. }) if key == inline::HIGHLIGHT)
        );
        assert!(
            matches!(c_rule("https://example.com "), Some(InputRule::Mark { ref key, .. }) if key == inline::LINK)
        );

        for forbidden in [
            "# ", "## ", "### ", "--- ", "___ ", "*** ", "``` ", "```rs ",
        ] {
            assert_eq!(c_rule(forbidden), None, "comment must ignore {forbidden:?}");
        }
    }
}
