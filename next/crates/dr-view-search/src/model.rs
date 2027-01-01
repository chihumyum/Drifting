//! Search display DTOs shared by canonical v3 results.
use std::ops::Range;
/// Where in its owner a hit is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    Title,
    Summary,
    Body,
    Description,
    Patch,
}
/// One hit, ready to draw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub field: Field,
    pub snippet: String,
    /// The match in `snippet`, in bytes.
    pub highlight: Range<usize>,
    /// The prose paragraph (body hits).
    pub paragraph: Option<u32>,
}
/// One line of the result list: a group's header or one of its rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Header(usize),
    Hit(usize, usize),
}
pub fn char_range(s: &str, start: usize, len: usize) -> Range<usize> {
    let mut idx = s
        .char_indices()
        .map(|(i, _)| i)
        .chain(std::iter::once(s.len()));
    let from = idx.by_ref().nth(start).unwrap_or(s.len());
    let to = if len == 0 {
        from
    } else {
        idx.nth(len - 1).unwrap_or(s.len())
    };
    from..to
}
/// How much stands before the match in a phone's column, in half-width
/// letters: six Chinese characters.
const BEFORE: usize = 12;
/// A hit's words and the match in them, as a phone's column draws them. It
/// holds some seventeen characters where the desktop's panel has room for
/// all there are before the match (24, `dr_store::index`), so the ones far
/// before it go, or the word looked for would stand past the line's end.
pub fn near(snippet: &str, found: &Range<usize>) -> (String, Range<usize>) {
    let mut room = BEFORE;
    let from = snippet[..found.start]
        .char_indices()
        .rev()
        .take_while(|(_, c)| {
            let wide = if c.is_ascii() { 1 } else { 2 };
            let fits = wide <= room;
            room = room.saturating_sub(wide);
            fits
        })
        .last()
        .map_or(found.start, |(at, _)| at);
    if from == 0 || found.is_empty() {
        return (snippet.to_owned(), found.clone());
    }
    const CUT: &str = "…";
    let moved = |at: usize| at - from + CUT.len();
    (
        format!("{CUT}{}", &snippet[from..]),
        moved(found.start)..moved(found.end),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A phone's column holds some seventeen Chinese characters of a hit:
    /// the word looked for is among them (X-r4p-9).
    #[test]
    fn a_phones_row_shows_the_word_that_was_found() {
        let snippet = "对方把刚才的话从头再说一遍。潮水正在退去，远处的灯塔亮了一下";
        let at = snippet.find('灯').unwrap();
        let (text, found) = near(snippet, &(at..at + '灯'.len_utf8()));
        assert_eq!(text, "…退去，远处的灯塔亮了一下");
        assert_eq!(&text[found], "灯");

        // Half as wide a letter, twice as many of them.
        let snippet = "she wrote that the keeper had lit the lamp again";
        let at = snippet.find("lamp").unwrap();
        let (text, found) = near(snippet, &(at..at + 4));
        assert_eq!(text, "…had lit the lamp again");
        assert_eq!(&text[found], "lamp");
    }

    /// What stands near enough to the beginning is left as it is.
    #[test]
    fn a_hit_near_the_beginning_keeps_its_beginning() {
        for snippet in ["灯镜边缘反复擦拭", "先记下了灯镜边缘"] {
            let at = snippet.find('灯').unwrap();
            let found = at..at + '灯'.len_utf8();
            assert_eq!(near(snippet, &found), (snippet.to_owned(), found));
        }
        assert_eq!(
            near("没有标出来的", &(0..0)),
            ("没有标出来的".to_owned(), 0..0)
        );
    }
}
