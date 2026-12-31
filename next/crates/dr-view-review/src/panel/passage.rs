//! The passage a comment is on, over the comment on its page (a phone's
//! filled panel), in its card opened out and in the sheet beside the filled
//! list: its words in the middle of the room there is, their paragraph
//! around them and the paragraphs before and after that one as far as the
//! room goes. Farther off they are fainter, and they go out at the room's
//! edges where the text goes on.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use dr_ui::Theme;
use dr_ui::fonts::Role;
use dr_ui::style::DrStyled as _;
use dr_ui::tokens::color::{Palette, Rgb};
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, ElementId, HighlightStyle,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, SharedString, Styled as _,
    Window, canvas, div, linear_color_stop, linear_gradient, point, px, size,
};

use crate::v3::Passage;

/// How far out the text is at an edge it goes on past.
const GONE: f32 = 0.86;
/// Rows of the text around a comment's words there are at the least, where
/// these take more than the room.
const ROUND: f32 = 4.0;

/// How a passage is set.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Look {
    /// The size and rows of its text.
    text: f32,
    line: f32,
    /// Between two paragraphs.
    gap: f32,
    /// How high the text goes out at an edge.
    fade: f32,
    /// What it goes out into.
    ground: Rgb,
}

impl Look {
    /// On a phone's page.
    pub(super) fn page(theme: &Theme) -> Self {
        Self {
            text: 19.0,
            line: 35.0,
            gap: 14.0,
            fade: 66.0,
            ground: theme.palette.desk,
        }
    }

    /// In a column beside the prose, over `ground`: as small as the words a
    /// card shows of it.
    pub(crate) fn beside(theme: &Theme, ground: Rgb) -> Self {
        let text = theme.scale.secondary;
        let line = (text * 1.75).round();
        Self {
            text,
            line,
            gap: 8.0,
            fade: line * 1.5,
            ground,
        }
    }

    /// What of a row may be past an edge with its words still whole.
    fn leading(&self) -> f32 {
        (self.line - self.text) * 0.375
    }
}

/// One paragraph: its text, and which bytes of it are the comment's.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Paragraph {
    text: SharedString,
    held: Option<Range<usize>>,
}

/// The passage's paragraphs that have words, in order.
fn paragraphs(passage: &Passage) -> Vec<Paragraph> {
    let text = format!("{}{}{}", passage.before, passage.quote, passage.after);
    let held = passage.before.len()..passage.before.len() + passage.quote.len();
    let mut from = 0;
    let mut out = Vec::new();
    for line in text.split('\n') {
        let here = from..from + line.len();
        from = here.end + 1;
        // A picture or a table stands as one character of its own.
        if line.chars().all(|c| c.is_whitespace() || c == '\u{FFFC}') {
            continue;
        }
        let (a, b) = (held.start.max(here.start), held.end.min(here.end));
        out.push(Paragraph {
            text: line.to_owned().into(),
            held: (a < b).then(|| a - here.start..b - here.start),
        });
    }
    out
}

/// How far down a text `total` high starts to show in a room `room` high,
/// for `held` of it to be in the middle: never past its ends, and from its
/// first row when `held` is higher than the room. Less than nothing: it is
/// shorter than the room, and stands in its middle.
fn start(total: f32, held: (f32, f32), room: f32, line: f32) -> f32 {
    if total <= room {
        return (total - room) / 2.0;
    }
    let want = if held.1 - held.0 > room - 2.0 * line {
        held.0 - line
    } else {
        (held.0 + held.1 - room) / 2.0
    };
    want.clamp(0.0, total - room)
}

/// How the text ends at one edge of the room, in px from it: `cut`, of a row
/// the edge goes through, is not shown, and over the next `fade` it goes out.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct End {
    cut: f32,
    fade: f32,
}

/// The text's end at an edge with `cut` of a row inside it. `clear` from the
/// edge begin the comment's own words, which stay as they are; less than
/// nothing, they go on past it themselves.
fn end(cut: f32, clear: f32, look: &Look) -> End {
    let cut = if cut > look.line - look.leading() {
        0.0
    } else {
        cut
    };
    let fade = if clear < 0.0 {
        look.line
    } else {
        (clear - cut).clamp(0.0, look.fade)
    };
    End { cut, fade }
}

/// What is drawn of it, laid out.
struct Laid {
    paragraphs: Vec<AnyElement>,
    /// Its ends at the top and at the bottom, where it goes on.
    ends: [Option<End>; 2],
    /// How high all that was laid out is, and the comment's own words of it.
    high: f32,
    held: f32,
}

/// `passage` in a card or a sheet, `out` of the way from `from` high to
/// `room`: no higher than it is, and higher where the comment's own words
/// take more. `taken` keeps that height, for what stands under it and for
/// when it is drawn next.
#[allow(clippy::too_many_arguments)]
pub(crate) fn opened(
    id: ElementId,
    passage: &Passage,
    look: Look,
    room: f32,
    (from, out): (f32, f32),
    taken: Rc<Cell<Option<f32>>>,
    theme: &Theme,
) -> impl IntoElement + use<> {
    let full = taken.get().unwrap_or(room);
    let high = from.min(full) + (full - from.min(full)) * out;
    let kept = move |laid: &Laid, window: &mut Window, cx: &mut App| {
        let takes = laid.high.min(room.max(laid.held + ROUND * look.line));
        if taken.get().is_none_or(|was| (was - takes).abs() > 0.5) {
            taken.set(Some(takes));
            window.defer(cx, |window, _| window.refresh());
        }
    };
    div()
        .w_full()
        .flex_none()
        .h(px(high.max(0.0)))
        .flex()
        .flex_col()
        .child(drawn(id, passage, look, room, kept, theme))
}

/// `passage`, in all the room it is given.
pub(super) fn passage(id: ElementId, passage: &Passage, theme: &Theme) -> impl IntoElement + use<> {
    drawn(id, passage, Look::page(theme), 0.0, |_, _, _| {}, theme)
}

/// `passage` in the room there is; as much of it is laid out as `reach`
/// could show, where that is more. `told` hears what was laid out.
fn drawn<F: Fn(&Laid, &mut Window, &mut App) + 'static>(
    id: ElementId,
    passage: &Passage,
    look: Look,
    reach: f32,
    told: F,
    theme: &Theme,
) -> impl IntoElement + use<F> {
    let p = theme.palette;
    let paragraphs = paragraphs(passage);
    let desk = look.ground;
    // From `from` to `to` px in from the edge.
    let band = |bounds: Bounds<Pixels>, top: bool, from: f32, to: f32| {
        let y = if top {
            bounds.top() + px(from)
        } else {
            bounds.bottom() - px(to)
        };
        let high = size(bounds.size.width, px(to - from));
        Bounds::new(point(bounds.left(), y), high)
    };
    let ground = move |bounds: Bounds<Pixels>, end: End, top: bool| {
        let out = linear_gradient(
            if top { 0.0 } else { 180.0 },
            linear_color_stop(desk.alpha(0.0), 0.0),
            linear_color_stop(desk.alpha(GONE), 1.0),
        );
        [
            gpui::fill(band(bounds, top, 0.0, end.cut), desk.solid()),
            gpui::fill(band(bounds, top, end.cut, end.cut + end.fade), out),
        ]
    };
    let laid = move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
        let laid = lay(&id, &paragraphs, p, &look, reach, bounds, window, cx);
        told(&laid, window, cx);
        laid
    };
    div()
        .debug_selector(|| "review-page-passage".into())
        .flex_1()
        .min_h_0()
        .font_role(Role::Prose)
        .type_px(look.text, look.line)
        .child(
            canvas(laid, move |bounds, laid, window, cx| {
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    for mut paragraph in laid.paragraphs {
                        paragraph.paint(window, cx);
                    }
                    for (end, top) in laid.ends.into_iter().zip([true, false]) {
                        for quad in end.into_iter().flat_map(|end| ground(bounds, end, top)) {
                            window.paint_quad(quad);
                        }
                    }
                });
            })
            .size_full(),
        )
}

#[allow(clippy::too_many_arguments)]
fn lay(
    id: &ElementId,
    paragraphs: &[Paragraph],
    p: &Palette,
    look: &Look,
    reach: f32,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> Laid {
    let none = Laid {
        paragraphs: Vec::new(),
        ends: [None; 2],
        high: 0.0,
        held: 0.0,
    };
    let (line, gap) = (look.line, look.gap);
    let (width, room) = (bounds.size.width, f32::from(bounds.size.height));
    let reach = reach.max(room);
    let first = paragraphs.iter().position(|it| it.held.is_some());
    let last = paragraphs.iter().rposition(|it| it.held.is_some());
    let (Some(first), Some(last)) = (first, last) else {
        return none;
    };
    if reach <= 0.0 || width <= px(0.0) {
        return none;
    }
    let space = size(AvailableSpace::Definite(width), AvailableSpace::MinContent);
    let set = |ix: usize, window: &mut Window, cx: &mut App| {
        let mut el = element(id, ix, first, last, &paragraphs[ix], p);
        let high = f32::from(el.layout_as_root(space, window, cx).height);
        (el, high)
    };
    // The comment's own, then outward, as many as the room could show.
    let mut own: Vec<(AnyElement, f32)> = Vec::new();
    for ix in first..=last {
        own.push(set(ix, window, cx));
    }
    let mut before: Vec<(AnyElement, f32)> = Vec::new();
    let mut high = 0.0;
    for ix in (0..first).rev() {
        if high > reach {
            break;
        }
        let one = set(ix, window, cx);
        high += one.1 + gap;
        before.push(one);
    }
    let mut after: Vec<(AnyElement, f32)> = Vec::new();
    let mut below = 0.0;
    for ix in last + 1..paragraphs.len() {
        if below > reach {
            break;
        }
        let one = set(ix, window, cx);
        below += one.1 + gap;
        after.push(one);
    }
    let rows = |ix: usize, end: bool, window: &Window| {
        let held = paragraphs[ix].held.clone().unwrap_or_default();
        let at = if end { held.end } else { held.start };
        row_of(&paragraphs[ix].text, at, width, line, window) + if end { line } else { 0.0 }
    };
    let own_high: f32 = own.iter().map(|one| one.1 + gap).sum::<f32>() - gap;
    let last_top = own_high - own.last().map_or(0.0, |one| one.1);
    let held = (
        high + rows(first, false, window),
        high + last_top + rows(last, true, window),
    );
    let total = high + own_high + below;
    let from = start(total, held, room, line).round();
    let mut y = -from;
    let mut out = Vec::new();
    // What is inside of the rows the two edges go through.
    let mut cut = [0.0_f32; 2];
    for (mut el, high) in before.into_iter().rev().chain(own).chain(after) {
        if y + high > 0.0 && y < room {
            el.prepaint_at(bounds.origin + point(px(0.0), px(y)), window, cx);
            out.push(el);
            if y < 0.0 {
                cut[0] = y.rem_euclid(line);
            }
            if y + high > room {
                cut[1] = (room - y).rem_euclid(line);
            }
        }
        y += high + gap;
    }
    Laid {
        paragraphs: out,
        ends: [
            (from > 0.0).then(|| end(cut[0], held.0 - from, look)),
            (from + room < total).then(|| end(cut[1], from + room - held.1, look)),
        ],
        high: total,
        held: held.1 - held.0,
    }
}

/// How far down the row with byte `at` of `text` is.
fn row_of(text: &SharedString, at: usize, width: Pixels, line: f32, window: &Window) -> f32 {
    let style = window.text_style();
    let font_size = style.font_size.to_pixels(window.rem_size());
    let runs = [style.to_run(text.len())];
    window
        .text_system()
        .shape_text(text.clone(), font_size, &runs, Some(width), None)
        .ok()
        .and_then(|lines| lines.first()?.position_for_index(at, px(line)))
        .map_or(0.0, |at| f32::from(at.y))
}

fn element(
    id: &ElementId,
    ix: usize,
    first: usize,
    last: usize,
    paragraph: &Paragraph,
    p: &Palette,
) -> AnyElement {
    let marks = paragraph.held.clone().map(|held| {
        let mark = HighlightStyle {
            color: Some(p.ink(1).solid()),
            background_color: Some(p.comment.alpha(0.2)),
            ..HighlightStyle::default()
        };
        (held, mark)
    });
    let own = paragraph.held.is_some();
    let away = if ix < first {
        ix as isize - first as isize
    } else {
        ix as isize - last.min(ix) as isize
    };
    div()
        .debug_selector(move || format!("review-passage-{away}"))
        .w_full()
        .text_color(p.ink(if own { 3 } else { 4 }).solid())
        .child(
            dr_ui::selectable::selectable(
                ElementId::NamedChild(std::sync::Arc::new(id.clone()), format!("{ix}").into()),
                paragraph.text.clone(),
            )
            .highlights(marks),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: f32 = 35.0;
    const FADE: f32 = 66.0;
    const LOOK: Look = Look {
        text: 19.0,
        line: LINE,
        gap: 14.0,
        fade: FADE,
        ground: Rgb::hex(0xffffff),
    };

    fn passage(before: &str, quote: &str, after: &str) -> Passage {
        Passage {
            before: before.into(),
            quote: quote.into(),
            after: after.into(),
        }
    }

    #[test]
    fn a_passage_is_its_paragraphs_with_words_and_what_is_held_of_each() {
        let of = |p: &Passage| {
            paragraphs(p)
                .into_iter()
                .map(|one| {
                    let held = one.held.map(|r| one.text[r].to_owned());
                    (one.text.to_string(), held)
                })
                .collect::<Vec<_>>()
        };
        let line = |text: &str, held: Option<&str>| (text.to_owned(), held.map(str::to_owned));
        assert_eq!(
            of(&passage(
                "天亮了。\n\n阿Q",
                "打了王胡",
                "。\n\u{FFFC}\n没人。\n"
            )),
            [
                line("天亮了。", None),
                line("阿Q打了王胡。", Some("打了王胡")),
                line("没人。", None),
            ]
        );
        // Over two paragraphs, and on the end of the first.
        assert_eq!(
            of(&passage("甲乙", "丙\n丁", "戊")),
            [line("甲乙丙", Some("丙")), line("丁戊", Some("丁"))]
        );
        assert_eq!(
            of(&passage("", "只有这句", "")),
            [line("只有这句", Some("只有这句"))]
        );
    }

    #[test]
    fn the_text_ends_on_whole_rows_and_goes_out_beside_what_is_held() {
        let of = |cut, fade| End { cut, fade };
        let end = |cut, clear| end(cut, clear, &LOOK);
        assert_eq!(end(0.0, 300.0), of(0.0, FADE));
        assert_eq!(end(20.0, 300.0), of(20.0, FADE));
        // All of the row's words are inside.
        assert_eq!(end(32.0, 300.0), of(0.0, FADE));
        // No more than up to the comment's own words.
        assert_eq!(end(20.0, 40.0), of(20.0, 20.0));
        assert_eq!(end(20.0, 20.0), of(20.0, 0.0));
        // They go on past the edge themselves.
        assert_eq!(end(20.0, -400.0), of(20.0, LINE));
    }

    #[test]
    fn what_is_held_stands_in_the_middle_as_far_as_the_text_goes() {
        let start = |total, held, room| start(total, held, room, LINE);
        // Shorter than the room: all of it in the middle.
        assert_eq!(start(100.0, (0.0, 35.0), 300.0), -100.0);
        // Longer: the held words are.
        assert_eq!(start(2000.0, (1000.0, 1100.0), 500.0), 800.0);
        // Not past an end.
        assert_eq!(start(2000.0, (0.0, 35.0), 500.0), 0.0);
        assert_eq!(start(2000.0, (1965.0, 2000.0), 500.0), 1500.0);
        // Higher than the room: read from its first row.
        assert_eq!(start(2000.0, (600.0, 1400.0), 500.0), 565.0);
    }
}
