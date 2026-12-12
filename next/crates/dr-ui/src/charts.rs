//! Shared calendar, heatmap intensity, and dashed-line chart primitives used
//! across stats dashboards and shelf activity art.

use gpui::{Bounds, Hsla, Window, fill, point, px, size};

use crate::tokens::Palette;

/// Number of columns (weeks) in a 1-year activity heatmap.
pub const HEATMAP_WEEKS: usize = 53;

/// `(year, month 1..=12, day)` parsed from `YYYY-MM-DD`.
pub fn ymd(day: &str) -> (i64, usize, u32) {
    let part = |r: std::ops::Range<usize>| day.get(r).and_then(|s| s.parse().ok());
    (
        part(0..4).unwrap_or(1970),
        part(5..7).unwrap_or(1).clamp(1, 12) as usize,
        part(8..10).unwrap_or(1) as u32,
    )
}

/// Days since 1970-01-01 (Howard Hinnant's `days_from_civil`).
pub fn day_number(day: &str) -> i64 {
    let (y, m, d) = ymd(day);
    let (m, d) = (m as i64, i64::from(d));
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Date `n` days after 1970-01-01 as `YYYY-MM-DD`.
pub fn day_of_number(n: i64) -> String {
    let z = n + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Weekday index: 0 = Monday .. 6 = Sunday.
pub fn weekday(day: &str) -> usize {
    const EPOCH_THURSDAY: i64 = 3;
    (day_number(day) + EPOCH_THURSDAY).rem_euclid(7) as usize
}

/// The Monday starting the [`HEATMAP_WEEKS`]-week heatmap whose last week holds `today`.
pub fn heatmap_start(today: &str) -> String {
    day_of_number(day_number(today) - weekday(today) as i64 - (HEATMAP_WEEKS as i64 - 1) * 7)
}

/// Compact axis date (`MM-DD`).
pub fn short_date(day: &str) -> &str {
    day.get(5..10).unwrap_or(day)
}

/// Maps a non-negative count against sorted non-zero values into a 5-step
/// quartile level (`0` for empty, `1..=4` for active quartiles).
pub fn quartile_level(value: u64, sorted_nonzero: &[u64]) -> u8 {
    if value == 0 || sorted_nonzero.is_empty() {
        return 0;
    }
    let n = sorted_nonzero.len();
    let q1 = sorted_nonzero[(n - 1) / 4];
    let q2 = sorted_nonzero[(n - 1) / 2];
    let q3 = sorted_nonzero[((n - 1) * 3) / 4];
    if value <= q1 {
        1
    } else if value <= q2 {
        2
    } else if value <= q3 {
        3
    } else {
        4
    }
}

/// 5-step sand-ink intensity scale (`0` = empty, `1..=4` = active) calibrated
/// for both light and dark palettes.
pub fn heat_level_color(p: &Palette, level: u8) -> Hsla {
    if p.dark {
        match level {
            0 => p.ink(1).alpha(0.06),
            1 => p.accent.alpha(0.28),
            2 => p.accent.alpha(0.50),
            3 => p.accent.alpha(0.74),
            _ => p.accent.alpha(0.95),
        }
    } else {
        match level {
            0 => p.ink(1).alpha(0.05),
            1 => p.accent.alpha(0.24),
            2 => p.accent.alpha(0.46),
            3 => p.accent.alpha(0.70),
            _ => p.accent.alpha(0.94),
        }
    }
}

/// Paints a horizontal 1px dashed reference line from `x0` to `x1` at `y`.
pub fn paint_dashed_hline(window: &mut Window, x0: f32, x1: f32, y: f32, color: Hsla) {
    let dash = 4.0f32;
    let gap = 3.0f32;
    let mut x = x0;
    while x < x1 {
        let seg = dash.min(x1 - x);
        if seg > 0.0 {
            window.paint_quad(fill(
                Bounds::new(point(px(x), px(y)), size(px(seg), px(1.0))),
                color,
            ));
        }
        x += dash + gap;
    }
}

/// Paints a vertical 1px dashed guide line from `y0` to `y1` at `x`.
pub fn paint_dashed_vline(window: &mut Window, x: f32, y0: f32, y1: f32, color: Hsla) {
    let dash = 3.0f32;
    let gap = 3.0f32;
    let mut y = y0;
    while y < y1 {
        let seg = dash.min(y1 - y);
        if seg > 0.0 {
            window.paint_quad(fill(
                Bounds::new(point(px(x), px(y)), size(px(1.0), px(seg))),
                color,
            ));
        }
        y += dash + gap;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_date_math_round_trips_and_aligns_heatmap_to_monday() {
        assert_eq!(day_number("1970-01-01"), 0);
        assert_eq!(weekday("1970-01-01"), 3);
        assert_eq!(day_of_number(day_number("2024-02-29")), "2024-02-29");
        assert_eq!(day_of_number(day_number("2026-12-12")), "2026-12-12");
        assert_eq!(weekday("2026-12-12"), 5);
        let start = heatmap_start("2026-12-12");
        assert_eq!(weekday(&start), 0);
        let span = day_number("2026-12-12") - day_number(&start) + 1;
        assert_eq!(span, 52 * 7 + 6);
        assert_eq!(short_date("2026-12-12"), "12-12");
    }

    #[test]
    fn quartile_level_and_heat_scale_are_monotonic() {
        let sorted = [100, 200, 400, 800, 1200, 2000, 3000, 5000];
        assert_eq!(quartile_level(0, &sorted), 0);
        assert_eq!(quartile_level(150, &sorted), 1);
        assert_eq!(quartile_level(500, &sorted), 2);
        assert_eq!(quartile_level(1500, &sorted), 3);
        assert_eq!(quartile_level(5000, &sorted), 4);
        for palette in [Palette::LIGHT, Palette::DARK] {
            let alphas: Vec<f32> = (0..=4).map(|l| heat_level_color(&palette, l).a).collect();
            for pair in alphas.windows(2) {
                assert!(pair[1] > pair[0]);
            }
        }
    }
}
