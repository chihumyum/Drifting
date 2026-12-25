//! A v3 timeline has no manuscript axis or synthetic lanes.
use dr_shell::book::v3::BookV3;
use dr_workspace::commands::v3::types::{FieldValue, TimelinePin, TimelinePlacement, TimelineView};
use gpui::{Font, Hsla, Pixels, SharedString, TextRun, Window};
use std::collections::{BTreeMap, BTreeSet};

/// How wide a card without a span is drawn; the kernel places entries at the
/// end of the scale after it (`dr_model::v3::timeline_scale_end`).
pub const DEFAULT_SPAN: f64 = dr_model::v3::DEFAULT_PLACEMENT_SPAN;
/// The lane-name column in the bar (`W9Bottom`: `nameW` 96).
pub const RAIL: f32 = 96.0;
/// The lane-name column while the bottom panel fills (`W9Bottom`: 140).
pub const FILLED_RAIL: f32 = 140.0;
/// The narrowest the author can drag the lane-name column (2026-12-06):
/// the lane's mark and two or three characters of its name.
pub const RAIL_MIN: f32 = 72.0;
/// The widest it can be dragged.
pub const RAIL_MAX: f32 = 320.0;
/// How much of the scale stays beside the column however wide it is
/// dragged, so the ruler is never squeezed out of sight.
pub const TRACKS_MIN: f32 = 240.0;
/// The panel's header row (`DockSpace::STANDARD.head_height`).
pub const HEAD: f32 = dr_ui::tokens::DockSpace::STANDARD.head_height;
/// Top and bottom padding inside the ruler around its stacked layer boxes.
pub const RULER_PAD: f32 = 5.0;
/// Vertical gap between stacked ruler layer boxes.
pub const RULER_GAP: f32 = 3.0;
/// One explicit layer band in the ruler ([`pin_rows`]).
pub const PIN_ROW: f32 = 30.0;
/// Default 1-layer ruler height.
pub const RULER: f32 = 2.0 * RULER_PAD + PIN_ROW;
/// A lane in the bar at first. `W9Bottom` drew 36; the author found lanes
/// dragged into the bar too low (2026-12-03), so 48 (`DockSpace::STANDARD.row_height`).
pub const ROW: f32 = dr_ui::tokens::DockSpace::STANDARD.row_height;
/// A lane in the filled panel at first (`W9Bottom`: 76, `DockSpace::STANDARD.fill_row_height`).
pub const FILLED_ROW: f32 = dr_ui::tokens::DockSpace::STANDARD.fill_row_height;
/// The row with the one plus of the lane-name column: under the last lane,
/// its plus at the start of the row (2026-12-03; 2026-12-04 作者定：视图绑
/// 一个层级, so it makes an entry in the level the view binds).
pub const PLUS_ROW: f32 = 28.0;
/// Maximum visual width of a single-point pin pill in pixels.
pub const PIN_PILL_MAX: f32 = 180.0;
/// Minimum horizontal gap between two single-point pin pills on the same layer.
pub const PIN_PILL_GAP: f32 = 6.0;
/// The narrowest card (`W9Bottom`: 14); it is wider when the title's first
/// character needs it ([`card_min_width`]).
pub const MIN_CARD: f32 = 14.0;

/// Units of the scale between two ticks of the ruler: one cell (`格`) of
/// `W9Bottom`'s scale.
pub const TICK: f64 = 5.0;

/// How the timeline is spread out: `step` px between two ticks of the
/// ruler (one `格` of `W9Bottom`, [`TICK`] units of the scale), `band` px
/// for one lane. The bar and the filled panel each keep their own
/// (`W9Bottom`: `zb`, `zf`), each pinched on its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    pub step: f32,
    pub band: f32,
}

impl Scale {
    /// Px for one unit of the scale.
    pub fn unit(self) -> f32 {
        self.step / TICK as f32
    }

    /// Between `self` (at 0) and `to` (at 1).
    pub fn toward(self, to: Scale, t: f32) -> Scale {
        Scale {
            step: self.step + (to.step - self.step) * t,
            band: self.band + (to.band - self.band) * t,
        }
    }

    /// Kept within [`STEP_RANGE`] and [`BAND_RANGE`].
    pub fn clamped(self) -> Scale {
        Scale {
            step: self.step.clamp(STEP_RANGE.0, STEP_RANGE.1),
            band: self.band.clamp(BAND_RANGE.0, BAND_RANGE.1),
        }
    }
}

/// The bar's scale at first: 100 px a tick, a lane [`ROW`]. `W9Bottom`'s
/// `zb` drew 24 px a tick, so a card without a span ([`DEFAULT_SPAN`],
/// four units) was 19.2 px wide and showed one character; the author found
/// it too narrow (2026-12-04, 「底栏node默认宽度太窄了。」). Now such a card
/// is 80 px wide, as in the filled panel and as 0.1's timeline drew a
/// chapter at its first zoom (four grid units of 20 px).
pub const BAR: Scale = Scale {
    step: 100.0,
    band: ROW,
};
/// The filled panel's scale at first (`W9Bottom` `zf`: 100 px a tick, 76 a
/// lane).
pub const FILLED: Scale = Scale {
    step: 100.0,
    band: FILLED_ROW,
};
/// The phone's scale at first, at its half and filled: a card without a span
/// is 56 px along the story, so a book placed card after card shows four or
/// five of them across the drawer (the phone's prototype, 2026-12-25: 64 px
/// a chapter across, 68 down). The lane is the bar's, drawn as tall as the
/// density says; filled, the lanes share the width instead.
pub const PHONE: Scale = Scale {
    step: 70.0,
    band: ROW,
};
/// How far a tick can be pinched (`W9Bottom`: 12–200 px).
pub const STEP_RANGE: (f32, f32) = (12.0, 200.0);
/// How far a lane can be pinched (`W9Bottom`: 28–140 px).
pub const BAND_RANGE: (f32, f32) = (28.0, 140.0);

#[derive(Clone, Debug)]
pub struct Lane {
    pub id: String,
    pub title: String,
    pub color: Option<String>,
    pub members: usize,
    pub clips: Vec<TimelinePlacement>,
}

/// The view's lanes: the entries living in the level it binds, in the left
/// column's order, whether or not they take entries from elsewhere
/// (2026-12-04 作者定：视图绑一个层级; the kernel's `lanes`). A lane holds
/// what is hung on it, not what lives under it (DV, 2026-11-16).
pub fn lanes(book: &BookV3, view: &TimelineView) -> Vec<Lane> {
    let mut membership: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for m in &book.memberships {
        membership.entry(&m.host).or_default().insert(&m.member);
    }
    view.lanes
        .iter()
        .filter_map(|lane| {
            let e = book.entry(lane).filter(|e| e.deleted_at.is_none())?;
            let mut in_lane: BTreeSet<&str> = BTreeSet::new();
            if let Some(ms) = membership.get(lane.as_str()) {
                for &m in ms {
                    if book.entry(m).is_some_and(|me| me.deleted_at.is_none()) {
                        in_lane.insert(m);
                    }
                }
            }
            let clips = view
                .placements
                .iter()
                .filter(|p| in_lane.contains(p.entry.as_str()))
                .cloned()
                .collect();
            Some(Lane {
                id: lane.clone(),
                title: e.title.clone(),
                color: book.appearance(&e.id).and_then(|a| a.color),
                members: in_lane.len(),
                clips,
            })
        })
        .collect()
}

/// Explicit 0-based ruler layer of `pin` (omitted or `0` is layer `0`).
pub fn pin_layer(pin: &TimelinePin) -> usize {
    pin.row.unwrap_or(0) as usize
}

/// Which explicit ruler layer each single-point pin sits on. Pins never
/// auto-stack on collision; layers are created and assigned explicitly.
pub fn pin_rows(pins: &[TimelinePin]) -> BTreeMap<String, usize> {
    pins.iter()
        .filter(|p| p.at.is_finite())
        .map(|p| (p.id.clone(), pin_layer(p)))
        .collect()
}

pub fn ruler_height(layers: usize) -> f32 {
    let layers = layers.max(1);
    2.0 * RULER_PAD + layers as f32 * PIN_ROW + layers.saturating_sub(1) as f32 * RULER_GAP
}

/// Vertical offset from the top of `v3-time-ruler` to the top of `layer`.
pub fn ruler_layer_top(layer: usize) -> f32 {
    RULER_PAD + layer as f32 * (PIN_ROW + RULER_GAP)
}

/// Which ruler layer contains local y `rel_y` inside `v3-time-ruler`,
/// returning `None` when `rel_y` is outside the ruler vertically.
pub fn ruler_layer_at(rel_y: f32, layers: usize) -> Option<usize> {
    let layers = layers.max(1);
    let total = ruler_height(layers);
    if rel_y < 0.0 || rel_y > total {
        return None;
    }
    let stride = PIN_ROW + RULER_GAP;
    let idx = ((rel_y - RULER_PAD + RULER_GAP * 0.5) / stride).floor();
    Some((idx.max(0.0) as usize).min(layers - 1))
}

/// How wide the lanes' paper is drawn: the scale out to its last card,
/// then one more `visible` width (the tracks' width on screen), and never
/// under twice that, so the paper reaches past the right edge however wide
/// the panel is and a card can be dropped anywhere in sight; dragging one
/// to the far end opens another screen of paper (2026-12-03).
pub fn paper_width(scale_px: f32, visible: f32) -> f32 {
    let visible = visible.max(0.0);
    (scale_px.max(0.0) + visible)
        .max(2.0 * visible)
        .clamp(800.0, 10_000_000.0)
}

pub fn extent(view: &TimelineView) -> (f64, f64) {
    let min = view
        .placements
        .iter()
        .map(|p| p.at)
        .chain(view.pins.iter().map(|p| p.at))
        .fold(0.0, f64::min)
        .floor();
    let max = view
        .placements
        .iter()
        .map(|p| p.at + p.span.unwrap_or(DEFAULT_SPAN))
        .chain(view.pins.iter().map(|p| p.at))
        .fold(40.0, f64::max)
        .ceil()
        + 12.0;
    (min, max)
}

/// Extracts the configured summary text field of `entry_id`, if non-empty.
pub fn entry_summary(book: &BookV3, entry_id: &str) -> Option<String> {
    let entry = book.entry(entry_id)?;
    let tpl = book.template_of(entry_id)?;
    for m in &tpl.modules {
        if m.kind != "fields" {
            continue;
        }
        let Some(fmap) = entry.fields.get(&m.id) else {
            continue;
        };
        if let Some(sf) = m.config.summary_field.as_ref()
            && let Some(FieldValue::Text(s)) = fmap.get(sf)
        {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

/// The narrowest a card titled `title` may be drawn: its first whole
/// character with `pad_x` on each side, and never under [`MIN_CARD`]
/// (`kernel-v5.md` §17: the narrowest card still shows the title's first
/// whole characters).
pub fn card_min_width(
    title: &str,
    pad_x: f32,
    font_size: Pixels,
    font: Font,
    window: &Window,
) -> f32 {
    let Some(first) = title.chars().next() else {
        return MIN_CARD;
    };
    let text = SharedString::from(first.to_string());
    let run = TextRun {
        len: text.len(),
        font,
        color: Hsla::transparent_black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .layout_line(&text, font_size, &[run], None);
    (f32::from(line.width).ceil() + 2.0 * pad_x).max(MIN_CARD)
}

/// Returns the longest prefix of whole characters in `title` whose laid-out
/// width fits within `avail_w` (`kernel-v5.md` §17, `v5-tracks.md` T9.6:
/// narrowest cards show whole leading characters without half-glyph clipping
/// and without `…`).
pub fn slice_whole_chars(
    title: &str,
    avail_w: f32,
    font_size: Pixels,
    font: Font,
    window: &Window,
) -> String {
    if title.is_empty() || avail_w <= 2.0 {
        return String::new();
    }
    let shared = SharedString::from(title.to_owned());
    let run = TextRun {
        len: shared.len(),
        font,
        color: Hsla::transparent_black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .layout_line(&shared, font_size, &[run], None);
    if f32::from(line.width) <= avail_w + 0.5 {
        return title.to_owned();
    }
    let mut end = 0;
    for (idx, ch) in title.char_indices() {
        let next = idx + ch.len_utf8();
        if f32::from(line.x_for_index(next)) <= avail_w + 0.5 {
            end = next;
        } else {
            break;
        }
    }
    title[..end].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_paper_reaches_a_screen_past_the_scale_and_twice_the_panel_at_least() {
        // A short scale in a wide panel: twice the panel.
        assert_eq!(paper_width(250.0, 1200.0), 2400.0);
        // A long one: a screen past its end.
        assert_eq!(paper_width(5000.0, 1200.0), 6200.0);
        // Never under 800, even before the panel is measured.
        assert_eq!(paper_width(0.0, 0.0), 800.0);
        assert_eq!(paper_width(100.0, 300.0), 800.0);
    }

    #[test]
    fn pins_keep_their_explicit_layers_without_auto_stacking() {
        let pin = |id: &str, at: f64, label: &str, row: Option<u32>| TimelinePin {
            id: id.into(),
            at,
            span: None,
            label: label.into(),
            color: None,
            row,
            entry: None,
        };
        let rows = pin_rows(&[
            pin("a", 0.0, "Volume II", None),
            pin("b", 0.0, "Christmas 1811", None),
            pin("c", 1.0, "Near note", Some(0)),
            pin("d", 1.0, "Layer one", Some(1)),
            pin("e", 15.0, "Layer two", Some(2)),
        ]);
        assert_eq!(rows["a"], 0);
        assert_eq!(rows["b"], 0, "coincident pins stay on layer 0");
        assert_eq!(rows["c"], 0, "explicit row 0 stays on layer 0");
        assert_eq!(rows["d"], 1, "explicit row 1 stays on layer 1");
        assert_eq!(rows["e"], 2, "explicit row 2 stays on layer 2");
        assert_eq!(ruler_height(0), RULER);
        assert_eq!(ruler_height(1), RULER);
        assert_eq!(ruler_height(2), RULER + PIN_ROW + RULER_GAP);
        assert_eq!(ruler_height(3), RULER + 2.0 * (PIN_ROW + RULER_GAP));

        assert_eq!(ruler_layer_at(-1.0, 2), None);
        assert_eq!(ruler_layer_at(RULER_PAD + PIN_ROW * 0.5, 2), Some(0));
        assert_eq!(
            ruler_layer_at(ruler_layer_top(1) + PIN_ROW * 0.5, 2),
            Some(1)
        );
        assert_eq!(ruler_layer_at(ruler_height(2) + 1.0, 2), None);
    }

    #[test]
    fn lanes_start_taller_in_the_bar_than_w9bottom_drew_them() {
        assert_eq!(BAR.band, 48.0);
        assert_eq!(FILLED.band, 76.0);
        assert!(BAR.band >= BAND_RANGE.0 && BAR.band <= BAND_RANGE.1);
    }

    /// 「底栏node默认宽度太窄了。」(2026-12-04): a card without a span
    /// starts 80 px wide in the bar (it was 19.2), as filled and as 0.1's
    /// timeline drew a chapter; both scales can still be pinched either
    /// way from there.
    #[test]
    fn a_card_without_a_span_starts_as_wide_as_in_0_1() {
        assert_eq!(DEFAULT_SPAN as f32 * BAR.unit(), 80.0);
        assert_eq!(DEFAULT_SPAN as f32 * FILLED.unit(), 80.0);
        for first in [BAR, FILLED] {
            assert!(first.step > STEP_RANGE.0 && first.step < STEP_RANGE.1);
        }
    }
}
