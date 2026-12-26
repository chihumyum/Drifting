//! The passage a comment is on, over the comment on its page (a phone's
//! filled panel): its words in the middle of the room there is, their
//! paragraph around them and the paragraphs before and after that one as far
//! as the room goes. Farther off they are fainter, and they go out at the
//! room's edges where the text goes on.

use std::ops::Range;

use dr_ui::Theme;
use dr_ui::fonts::Role;
use dr_ui::style::DrStyled as _;
use dr_ui::tokens::color::Palette;
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, ElementId, HighlightStyle,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, SharedString, Styled as _,
    Window, canvas, div, linear_color_stop, linear_gradient, point, px, size,
};

use crate::v3::Passage;

/// The passage's size and rows.
const TEXT: f32 = 19.0;
const LINE: f32 = 35.0;
/// Between two paragraphs.
const GAP: f32 = 14.0;
/// How high the text goes out at an edge, and how much of that is nothing
/// but the ground: a row cut by the edge is not seen.
const FADE: f32 = 76.0;
const GONE: f32 = 0.7;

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
fn start(total: f32, held: (f32, f32), room: f32) -> f32 {
    if total <= room {
        return (total - room) / 2.0;
    }
    let want = if held.1 - held.0 > room - 2.0 * LINE {
        held.0 - LINE
    } else {
        (held.0 + held.1 - room) / 2.0
    };
    want.clamp(0.0, total - room)
}

/// How high the text goes out at an edge it goes on past, `clear` of which
/// is not the comment's own words: not over those, as far as they leave
/// anything.
fn fade(more: bool, clear: f32) -> f32 {
    if more {
        clear.clamp(LINE * 0.4, FADE)
    } else {
        0.0
    }
}

/// What is drawn of it, laid out.
struct Laid {
    paragraphs: Vec<AnyElement>,
    /// How high it goes out at the top, and at the bottom.
    fades: [f32; 2],
}

/// `passage`, in all the room it is given.
pub(super) fn passage(id: ElementId, passage: &Passage, theme: &Theme) -> impl IntoElement + use<> {
    let p = theme.palette;
    let paragraphs = paragraphs(passage);
    let desk = p.desk;
    let ground = move |bounds: Bounds<Pixels>, h: f32, top: bool| {
        let h = px(h);
        let y = if top {
            bounds.top()
        } else {
            bounds.bottom() - h
        };
        let at = Bounds::new(point(bounds.left(), y), size(bounds.size.width, h));
        gpui::fill(
            at,
            linear_gradient(
                if top { 0.0 } else { 180.0 },
                linear_color_stop(desk.alpha(0.0), 0.0),
                linear_color_stop(desk.solid(), GONE),
            ),
        )
    };
    let laid = move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
        lay(&id, &paragraphs, p, bounds, window, cx)
    };
    div()
        .debug_selector(|| "review-page-passage".into())
        .flex_1()
        .min_h_0()
        .font_role(Role::Prose)
        .type_px(TEXT, LINE)
        .child(
            canvas(laid, move |bounds, laid, window, cx| {
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    for mut paragraph in laid.paragraphs {
                        paragraph.paint(window, cx);
                    }
                    for (high, top) in laid.fades.into_iter().zip([true, false]) {
                        if high > 0.0 {
                            window.paint_quad(ground(bounds, high, top));
                        }
                    }
                });
            })
            .size_full(),
        )
}

fn lay(
    id: &ElementId,
    paragraphs: &[Paragraph],
    p: &Palette,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> Laid {
    let none = Laid {
        paragraphs: Vec::new(),
        fades: [0.0; 2],
    };
    let (width, room) = (bounds.size.width, f32::from(bounds.size.height));
    let first = paragraphs.iter().position(|it| it.held.is_some());
    let last = paragraphs.iter().rposition(|it| it.held.is_some());
    let (Some(first), Some(last)) = (first, last) else {
        return none;
    };
    if room <= 0.0 || width <= px(0.0) {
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
        if high > room {
            break;
        }
        let one = set(ix, window, cx);
        high += one.1 + GAP;
        before.push(one);
    }
    let mut after: Vec<(AnyElement, f32)> = Vec::new();
    let mut below = 0.0;
    for ix in last + 1..paragraphs.len() {
        if below > room {
            break;
        }
        let one = set(ix, window, cx);
        below += one.1 + GAP;
        after.push(one);
    }
    let rows = |ix: usize, end: bool, window: &Window| {
        let held = paragraphs[ix].held.clone().unwrap_or_default();
        let at = if end { held.end } else { held.start };
        row_of(&paragraphs[ix].text, at, width, window) + if end { LINE } else { 0.0 }
    };
    let own_high: f32 = own.iter().map(|one| one.1 + GAP).sum::<f32>() - GAP;
    let last_top = own_high - own.last().map_or(0.0, |one| one.1);
    let held = (
        high + rows(first, false, window),
        high + last_top + rows(last, true, window),
    );
    let total = high + own_high + below;
    let from = start(total, held, room).round();
    let mut y = -from;
    let mut out = Vec::new();
    for (mut el, high) in before.into_iter().rev().chain(own).chain(after) {
        if y + high > 0.0 && y < room {
            el.prepaint_at(bounds.origin + point(px(0.0), px(y)), window, cx);
            out.push(el);
        }
        y += high + GAP;
    }
    Laid {
        paragraphs: out,
        fades: [
            fade(from > 0.0, held.0 - from),
            fade(from + room < total, from + room - held.1),
        ],
    }
}

/// How far down the row with byte `at` of `text` is.
fn row_of(text: &SharedString, at: usize, width: Pixels, window: &Window) -> f32 {
    let style = window.text_style();
    let font_size = style.font_size.to_pixels(window.rem_size());
    let runs = [style.to_run(text.len())];
    window
        .text_system()
        .shape_text(text.clone(), font_size, &runs, Some(width), None)
        .ok()
        .and_then(|lines| lines.first()?.position_for_index(at, px(LINE)))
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
    fn the_text_goes_out_beside_what_is_held_and_not_over_it() {
        assert_eq!(fade(false, 300.0), 0.0);
        assert_eq!(fade(true, 300.0), FADE);
        assert_eq!(fade(true, 20.0), 20.0);
        // It is cut itself: a little of it.
        assert_eq!(fade(true, -400.0), 14.0);
    }

    #[test]
    fn what_is_held_stands_in_the_middle_as_far_as_the_text_goes() {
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
