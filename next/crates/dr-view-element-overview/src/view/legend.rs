//! What an island's legend and its empty line show at a zoom (r1206 FH).
//!
//! The legend (the island's mark, name, count, its × and +) is drawn at a
//! fixed size while the islands scale, so zoomed far out it ran past its
//! island into the next one and two names lay one on the other; an empty
//! island's 「还没有要素」 spilled out of its box. Now a legend keeps to its
//! island's own column (the island and the gap after it, where the next
//! island's border can stand): the × and + give way first, then the count,
//! then the name is cut with an ellipsis, and only when not even a letter
//! and the ellipsis fit is it hidden, leaving the mark. The empty line is
//! one line, drawn only when it fits inside the box.

use dr_ui::fonts::Role;
use gpui::{FontWeight, SharedString, TextRun, Window, px};

/// The legend's padding at its sides, and the gap between what it holds.
pub(super) const PAD_X: f32 = 6.0;
pub(super) const PAD_Y: f32 = 2.0;
pub(super) const GAP: f32 = 5.0;
/// The island's mark, its side.
pub(super) const MARK: f32 = 11.0;
/// The name's, the count's and the controls' type, px.
pub(super) const NAME_SIZE: f32 = 11.5;
pub(super) const COUNT_SIZE: f32 = 10.5;
pub(super) const PLUS_SIZE: f32 = 10.5;
pub(super) const UNPIN_SIZE: f32 = 10.0;
/// The + and the ×: their padding at the sides; the + its margin besides.
pub(super) const CONTROL_PAD_X: f32 = 4.0;
pub(super) const PLUS_MARGIN: f32 = 4.0;
/// The empty line's type, px, and its margin above.
pub(super) const EMPTY_SIZE: f32 = 11.0;
pub(super) const EMPTY_TOP: f32 = 6.0;
/// How far short of the column's end the legend stops, px.
pub(super) const CLEAR: f32 = 3.0;
/// The island box's border.
const BORDER: f32 = 1.0;

/// The name as the legend draws it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Name {
    Whole,
    /// Cut with an ellipsis to this width, px.
    Cut(f32),
    Hidden,
}

/// What of a legend shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Fit {
    pub name: Name,
    pub count: bool,
    /// The × and the +.
    pub controls: bool,
}

impl Fit {
    pub(super) const ALL: Fit = Fit {
        name: Name::Whole,
        count: true,
        controls: true,
    };
}

/// The widths, px, of what a legend holds as drawn.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Parts {
    pub name: f32,
    pub count: f32,
    /// The × and the + there are, each with the gap before it and its own
    /// padding and margin.
    pub controls: f32,
}

/// The room, px, after the mark for a legend in a column `column` wide.
pub(super) fn room(column: f32) -> f32 {
    column - CLEAR - BORDER - PAD_X - MARK - GAP
}

/// The least room a cut name takes: about one letter and the ellipsis.
fn least_name() -> f32 {
    2.0 * NAME_SIZE
}

/// What of a legend fits in `room` (see [`room`]).
pub(super) fn fit(room: f32, parts: Parts) -> Fit {
    let count = GAP + parts.count;
    if parts.name + count + parts.controls <= room {
        return Fit::ALL;
    }
    let none = Fit {
        name: Name::Hidden,
        count: false,
        controls: false,
    };
    if parts.name + count <= room {
        return Fit {
            name: Name::Whole,
            count: true,
            ..none
        };
    }
    if parts.name <= room {
        return Fit {
            name: Name::Whole,
            ..none
        };
    }
    if room >= least_name() {
        return Fit {
            name: Name::Cut(room),
            ..none
        };
    }
    none
}

/// Whether the empty line, `text` px wide on lines `line` px high, fits in
/// a box `width` by `height` under a legend `legend` px high.
pub(super) fn empty_fits(width: f32, height: f32, text: f32, legend: f32, line: f32) -> bool {
    2.0 * BORDER + 2.0 * PAD_X + text <= width && 2.0 * BORDER + legend + EMPTY_TOP + line <= height
}

/// The legend's height, px, with names on lines `name_line` px high (only
/// the mark when the name is hidden).
pub(super) fn legend_height(fit: Fit, name_line: f32) -> f32 {
    let tallest = if fit.name == Name::Hidden {
        MARK
    } else {
        name_line.max(MARK)
    };
    2.0 * PAD_Y + tallest
}

/// `text`'s width, px, in the interface face at `size` and `weight`,
/// rounded up to a whole pixel (the layout rounds what it draws to the
/// pixel; a legend measured a hair short ran that hair past its column).
pub(super) fn text_width(
    window: &Window,
    text: &SharedString,
    size: f32,
    weight: FontWeight,
) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let run = TextRun {
        len: text.len(),
        font: Role::Ui.font(weight),
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    f32::from(
        window
            .text_system()
            .shape_line(text.clone(), px(size), &[run], None)
            .width,
    )
    .ceil()
}

/// A line's height, px, for type `size` px under the window's text style.
pub(super) fn line_height(window: &Window, size: f32) -> f32 {
    let mut style = window.text_style();
    style.font_size = px(size).into();
    f32::from(style.line_height_in_pixels(window.rem_size()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PARTS: Parts = Parts {
        name: 46.0,
        count: 6.0,
        controls: 23.0,
    };

    #[test]
    fn with_room_for_all_the_legend_is_as_it_was() {
        assert_eq!(fit(200.0, PARTS), Fit::ALL);
        assert_eq!(fit(46.0 + 11.0 + 23.0, PARTS), Fit::ALL);
    }

    #[test]
    fn the_controls_give_way_then_the_count_then_the_name() {
        let f = fit(70.0, PARTS);
        assert_eq!((f.name, f.count, f.controls), (Name::Whole, true, false));
        let f = fit(50.0, PARTS);
        assert_eq!((f.name, f.count, f.controls), (Name::Whole, false, false));
        let f = fit(30.0, PARTS);
        assert_eq!(
            (f.name, f.count, f.controls),
            (Name::Cut(30.0), false, false)
        );
        let f = fit(10.0, PARTS);
        assert_eq!((f.name, f.count, f.controls), (Name::Hidden, false, false));
    }

    #[test]
    fn the_room_is_the_column_less_the_mark_and_a_clearance() {
        // A two-cell island at the farthest zoom (0.4): 76.8 wide.
        assert!((room(76.8) - (76.8 - 3.0 - 1.0 - 6.0 - 11.0 - 5.0)).abs() < 1e-4);
    }

    #[test]
    fn the_empty_line_shows_only_where_it_fits() {
        // 「No elements yet」 about 78 wide, lines 17.8 high, under a legend
        // 22.6 high: a two-cell, one-row empty island at 0.9 (162 × 50.4)
        // holds it, at 0.5 (90 × 36, its least) it does not.
        assert!(empty_fits(162.0, 50.4, 78.0, 22.6, 17.8));
        assert!(!empty_fits(90.0, 36.0, 78.0, 22.6, 17.8));
        assert!(!empty_fits(90.0, 120.0, 78.0, 22.6, 17.8));
    }
}
