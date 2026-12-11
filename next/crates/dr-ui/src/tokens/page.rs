//! The chapter page around its text (`index.css` `.page`, `.page__folio`,
//! `.page__title`, `.page__sub`, `.page__rule`; `guide.css`
//! `.paper-empty-hints`;
//! `all-chapters.css` `.act-break`). These follow the paper, not the
//! interface's text size; px unless noted.

/// Above the folio line (the page's top padding).
pub const TOP: f32 = 48.0;
/// Below the text (the page's bottom padding): with the next page's top,
/// the space between chapters in the whole book.
pub const BOTTOM: f32 = 80.0;

/// The folio line 「第 N 章 · 故事线 · 字数」: index type in ink 4.
pub const FOLIO_SIZE: f32 = 9.5;
pub const FOLIO_LINE: f32 = 13.5;
/// Between its items, and between rows when it wraps.
pub const FOLIO_GAP: f32 = 12.0;
pub const FOLIO_ROW_GAP: f32 = 4.0;
/// From the storyline's dash to its name.
pub const FOLIO_MARK_GAP: f32 = 5.0;
/// Under its words, down to its dotted rule; then down to the title.
pub const FOLIO_PAD: f32 = 14.0;
pub const FOLIO_MARGIN: f32 = 28.0;

/// The title: the page's face at 42px on 1.3.
pub const TITLE_SIZE: f32 = 42.0;
pub const TITLE_LINE: f32 = 1.3;
pub const TITLE_GAP: f32 = 10.0;

/// The synopsis: two px under the text's size, on 1.5, ink 3.
pub const SYNOPSIS_LESS: f32 = 2.0;
pub const SYNOPSIS_LINE: f32 = 1.5;
/// Under the synopsis, down to the rule; under the rule, down to the text.
pub const SYNOPSIS_GAP: f32 = 28.0;
pub const RULE_GAP: f32 = 28.0;
