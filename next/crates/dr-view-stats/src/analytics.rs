//! Pure analytics, calendar math, and statistical distributions for universal
//! Markdown statistics (filled dashboard & interactive length rhythm).
//!
//! Zero GPUI dependency so every calculation is deterministic and unit-tested.

use dr_i18n::Locale;
use dr_workspace::commands::stats::WritingDaysOut;

/// Number of calendar weeks shown in the 365-day activity heatmap (Monday-aligned).
pub const HEATMAP_WEEKS: usize = 53;

/// Time-range selector for daily output and cumulative growth charts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TrendRange {
    #[default]
    D30,
    D90,
    D365,
}

impl TrendRange {
    pub const ALL: [TrendRange; 3] = [TrendRange::D30, TrendRange::D90, TrendRange::D365];

    pub const fn days(self) -> usize {
        match self {
            TrendRange::D30 => 30,
            TrendRange::D90 => 90,
            TrendRange::D365 => 365,
        }
    }

    pub const fn index(self) -> usize {
        match self {
            TrendRange::D30 => 0,
            TrendRange::D90 => 1,
            TrendRange::D365 => 2,
        }
    }

    pub const fn from_index(idx: usize) -> Self {
        match idx {
            1 => TrendRange::D90,
            2 => TrendRange::D365,
            _ => TrendRange::D30,
        }
    }
}

/// (year, month 1–12, day 1–31) of `YYYY-MM-DD`.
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

/// The date `n` days after 1970-01-01, formatted as `YYYY-MM-DD`.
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
    // 1970-01-01 was a Thursday (index 3).
    (day_number(day) + 3).rem_euclid(7) as usize
}

/// The Monday that begins the 53-week heatmap whose last week contains `today`.
pub fn heatmap_start(today: &str) -> String {
    day_of_number(day_number(today) - weekday(today) as i64 - (HEATMAP_WEEKS as i64 - 1) * 7)
}

const SHORT_MONTHS: [(Locale, [&str; 12]); 6] = [
    (
        Locale::En,
        [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ],
    ),
    (
        Locale::Es,
        [
            "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic",
        ],
    ),
    (
        Locale::De,
        [
            "Jan", "Feb", "Mär", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez",
        ],
    ),
    (
        Locale::Fr,
        [
            "janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.",
            "nov.", "déc.",
        ],
    ),
    (
        Locale::PtBr,
        [
            "jan.", "fev.", "mar.", "abr.", "mai.", "jun.", "jul.", "ago.", "set.", "out.", "nov.",
            "dez.",
        ],
    ),
    (
        Locale::Ko,
        [
            "1월", "2월", "3월", "4월", "5월", "6월", "7월", "8월", "9월", "10월", "11월", "12월",
        ],
    ),
];

/// Short month label for heatmap column headers (`11月`, `Nov`, `11월`, etc.).
pub fn short_month(day: &str, locale: Locale) -> String {
    let (_, m, _) = ymd(day);
    match locale {
        Locale::ZhCn | Locale::ZhTw | Locale::Ja => format!("{m}月"),
        _ => SHORT_MONTHS
            .iter()
            .find(|(l, _)| *l == locale)
            .map_or_else(|| m.to_string(), |(_, names)| names[m - 1].to_owned()),
    }
}

/// Compact axis date (`MM-DD`).
pub fn short_date(day: &str) -> &str {
    day.get(5..10).unwrap_or(day)
}

/// Builds a dense Monday-aligned 53-week series `(YYYY-MM-DD, words)` ending at
/// `today`, merging any live unflushed word delta for today.
pub fn build_daily_series(
    days_out: &WritingDaysOut,
    today: &str,
    mine_live: Option<i64>,
) -> Vec<(String, u64)> {
    let first = day_number(&heatmap_start(today));
    let last = day_number(today);
    if last < first {
        return Vec::new();
    }
    let len = (last - first + 1) as usize;
    let mut series: Vec<(String, u64)> = (first..=last).map(|n| (day_of_number(n), 0u64)).collect();

    for entry in &days_out.days {
        let idx = day_number(&entry.day) - first;
        if idx >= 0 && (idx as usize) < len {
            series[idx as usize].1 = entry.words.max(0) as u64;
        }
    }

    // Apply live today delta onto the final day slot.
    let live_today = crate::model::today_words(days_out, mine_live).max(0) as u64;
    if let Some(last_slot) = series.last_mut() {
        last_slot.1 = live_today;
    }
    series
}

/// Quartile thresholds for 5-level heatmap intensity (`0` = none, `1..=4` = quartiles).
pub fn heat_thresholds(daily: &[u64]) -> [u64; 3] {
    let mut written: Vec<u64> = daily.iter().copied().filter(|&w| w > 0).collect();
    written.sort_unstable();
    let at = |fraction: f64| {
        if written.is_empty() {
            return 1;
        }
        let i = ((fraction * written.len() as f64).floor() as usize).min(written.len() - 1);
        written[i]
    };
    [at(0.25), at(0.5), at(0.75)]
}

pub fn heat_level(words: u64, thresholds: [u64; 3]) -> u8 {
    match words {
        0 => 0,
        w if w <= thresholds[0] => 1,
        w if w <= thresholds[1] => 2,
        w if w <= thresholds[2] => 3,
        _ => 4,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeatmapCell {
    pub day: String,
    pub words: u64,
    pub level: u8,
    pub hit_target: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeatmapGrid {
    pub cells: Vec<HeatmapCell>,
    pub columns: usize,
    pub total_words: u64,
    pub active_days: usize,
    pub month_labels: Vec<(usize, String)>,
}

/// Builds the 53×7 calendar heatmap grid from a Monday-aligned daily series.
pub fn build_heatmap(
    series: &[(String, u64)],
    daily_target: Option<i64>,
    locale: Locale,
) -> HeatmapGrid {
    let target = daily_target.filter(|&t| t > 0).map(|t| t as u64);
    let counts: Vec<u64> = series.iter().map(|(_, w)| *w).collect();
    let thresholds = heat_thresholds(&counts);
    let columns = series.len().div_ceil(7);

    let mut total_words = 0u64;
    let mut active_days = 0usize;
    let mut cells = Vec::with_capacity(series.len());
    for (day, words) in series {
        total_words += *words;
        if *words > 0 {
            active_days += 1;
        }
        cells.push(HeatmapCell {
            day: day.clone(),
            words: *words,
            level: heat_level(*words, thresholds),
            hit_target: target.is_some_and(|t| *words >= t),
        });
    }

    let mut month_labels = Vec::new();
    let mut last_col: isize = -9;
    for (i, (day, _)) in series.iter().enumerate() {
        let col = (i / 7) as isize;
        if !day.ends_with("-01") || col - last_col < 3 || col > columns as isize - 2 {
            continue;
        }
        month_labels.push((col as usize, short_month(day, locale)));
        last_col = col;
    }

    HeatmapGrid {
        cells,
        columns,
        total_words,
        active_days,
        month_labels,
    }
}

/// Aggregated writing KPIs computed from the full daily series.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WritingKpis {
    pub today_words: u64,
    pub week_words: u64,
    pub active_days_30: usize,
    pub current_streak: u32,
    pub longest_streak: u32,
    pub best_day: Option<(String, u64)>,
}

pub fn compute_writing_kpis(series: &[(String, u64)]) -> WritingKpis {
    let n = series.len();
    if n == 0 {
        return WritingKpis::default();
    }
    let today_words = series[n - 1].1;
    let week_words: u64 = series[n.saturating_sub(7)..].iter().map(|(_, w)| *w).sum();
    let active_days_30 = series[n.saturating_sub(30)..]
        .iter()
        .filter(|(_, w)| *w > 0)
        .count();
    let current_streak = series.iter().rev().take_while(|(_, w)| *w > 0).count() as u32;

    let mut longest_streak = 0u32;
    let mut run = 0u32;
    let mut best_day: Option<(String, u64)> = None;
    for (day, words) in series {
        if *words > 0 {
            run += 1;
            if run > longest_streak {
                longest_streak = run;
            }
            // Prefer the most recent date on ties (`>=`).
            if best_day.as_ref().is_none_or(|(_, bw)| *words >= *bw) {
                best_day = Some((day.clone(), *words));
            }
        } else {
            run = 0;
        }
    }

    WritingKpis {
        today_words,
        week_words,
        active_days_30,
        current_streak,
        longest_streak,
        best_day,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DailyPoint {
    pub day: String,
    pub words: u64,
    pub rolling_avg_7: f64,
    pub hit_target: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DailyTrend {
    pub points: Vec<DailyPoint>,
    pub max_value: f64,
    pub hit_days: usize,
    pub total_days: usize,
    pub total_words: u64,
}

/// Computes daily output bars + trailing 7-day rolling average for `range`.
/// Uses prior days from `series` so the 7-day average at the start of the
/// selected window is accurate whenever history exists.
pub fn build_daily_trend(
    series: &[(String, u64)],
    range: TrendRange,
    daily_target: Option<i64>,
) -> DailyTrend {
    let target = daily_target.filter(|&t| t > 0).map(|t| t as u64);
    let want = range.days();
    let start = series.len().saturating_sub(want);

    let mut points = Vec::with_capacity(series.len().saturating_sub(start));
    let mut max_value = 0.0f64;
    let mut hit_days = 0usize;
    let mut total_words = 0u64;

    for i in start..series.len() {
        let win_start = i.saturating_sub(6);
        let win_slice = &series[win_start..=i];
        let win_sum: u64 = win_slice.iter().map(|(_, w)| *w).sum();
        let rolling = win_sum as f64 / win_slice.len().max(1) as f64;
        let (ref day, words) = series[i];
        let hit = target.is_some_and(|t| words >= t);
        if hit {
            hit_days += 1;
        }
        total_words += words;
        max_value = max_value.max(words as f64).max(rolling);
        points.push(DailyPoint {
            day: day.clone(),
            words,
            rolling_avg_7: rolling,
            hit_target: hit,
        });
    }

    if let Some(t) = target {
        max_value = max_value.max(t as f64 * 1.1);
    }
    if max_value <= 0.0 {
        max_value = 1.0;
    }

    DailyTrend {
        total_days: points.len(),
        points,
        max_value,
        hit_days,
        total_words,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CumulativePoint {
    pub day: String,
    pub total_words: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ProjectedEta {
    TargetReached,
    Days {
        days: u64,
        date: String,
        pace_per_day: f64,
    },
    NoPace,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CumulativeSeries {
    pub points: Vec<CumulativePoint>,
    pub min_words: u64,
    pub max_words: u64,
    pub net_gain: u64,
    pub eta: Option<ProjectedEta>,
}

/// Reconstructs cumulative word count over `range` backwards from `current_total`
/// using daily writing output deltas (floored at 0), and estimates target ETA
/// from recent 14-day (falling back to 30-day) writing pace.
pub fn build_cumulative_series(
    series: &[(String, u64)],
    current_total: u64,
    range: TrendRange,
    word_target: Option<i64>,
) -> CumulativeSeries {
    let want = range.days();
    let start = series.len().saturating_sub(want);
    let slice = &series[start..];

    let mut totals = vec![0u64; slice.len()];
    if !slice.is_empty() {
        let mut cursor = current_total;
        for i in (0..slice.len()).rev() {
            totals[i] = cursor;
            cursor = cursor.saturating_sub(slice[i].1);
        }
    }

    let points: Vec<CumulativePoint> = slice
        .iter()
        .zip(&totals)
        .map(|((day, _), &total_words)| CumulativePoint {
            day: day.clone(),
            total_words,
        })
        .collect();

    let min_words = totals.first().copied().unwrap_or(0);
    let mut max_words = totals.last().copied().unwrap_or(current_total);
    let net_gain = max_words.saturating_sub(min_words);

    let target = word_target.filter(|&t| t > 0).map(|t| t as u64);
    if let Some(t) = target {
        max_words = max_words.max(t);
    }

    let eta = target.map(|t| project_eta(series, current_total, t));

    CumulativeSeries {
        points,
        min_words,
        max_words: max_words.max(1),
        net_gain,
        eta,
    }
}

/// Estimates days and calendar date to reach `target_words` from `current_total`
/// using recent 14-day pace (falling back to 30-day pace when the last 14 days
/// have zero output).
pub fn project_eta(
    series: &[(String, u64)],
    current_total: u64,
    target_words: u64,
) -> ProjectedEta {
    if current_total >= target_words {
        return ProjectedEta::TargetReached;
    }
    let Some((today, _)) = series.last() else {
        return ProjectedEta::NoPace;
    };

    let pace_over = |window: usize| -> f64 {
        let take = series.len().min(window);
        if take == 0 {
            return 0.0;
        }
        let sum: u64 = series[series.len() - take..].iter().map(|(_, w)| *w).sum();
        sum as f64 / take as f64
    };

    let mut pace = pace_over(14);
    if pace <= 0.0 {
        pace = pace_over(30);
    }
    if pace <= 0.0 {
        return ProjectedEta::NoPace;
    }

    let remaining = (target_words - current_total) as f64;
    let days = (remaining / pace).ceil().clamp(1.0, 36_500.0) as u64;
    let date = day_of_number(day_number(today) + days as i64);
    ProjectedEta::Days {
        days,
        date,
        pace_per_day: pace,
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WeekdayBin {
    /// 0 = Monday .. 6 = Sunday.
    pub weekday: usize,
    pub avg_words: f64,
    pub total_words: u64,
    pub active_days: usize,
    pub sample_days: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WeekdayStats {
    pub bins: [WeekdayBin; 7],
    pub max_avg: f64,
    pub strongest: Option<usize>,
}

/// Aggregates average output per weekday (Mon–Sun) over the active writing span
/// (from the first day with words through today) so newly started projects are
/// not diluted by 50 empty prior weeks.
pub fn build_weekday_stats(series: &[(String, u64)]) -> WeekdayStats {
    let mut bins: [WeekdayBin; 7] = std::array::from_fn(|w| WeekdayBin {
        weekday: w,
        ..Default::default()
    });

    if let Some(first_active) = series.iter().position(|(_, w)| *w > 0) {
        for (day, words) in &series[first_active..] {
            let w = weekday(day);
            let bin = &mut bins[w];
            bin.total_words += *words;
            bin.sample_days += 1;
            if *words > 0 {
                bin.active_days += 1;
            }
        }
    }

    let mut max_avg = 0.0f64;
    let mut strongest = None;
    for (i, bin) in bins.iter_mut().enumerate() {
        if bin.sample_days > 0 {
            bin.avg_words = bin.total_words as f64 / bin.sample_days as f64;
        }
        if bin.avg_words > max_avg {
            max_avg = bin.avg_words;
            strongest = Some(i);
        }
    }

    WeekdayStats {
        bins,
        max_avg: if max_avg > 0.0 { max_avg } else { 1.0 },
        strongest,
    }
}

/// Summary statistics for interactive length rhythm bars.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RhythmStats {
    pub count: usize,
    pub total_words: u64,
    pub avg_words: f64,
    pub median_words: f64,
    pub max_words: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RhythmItemInfo {
    pub share_pct: f64,
    pub vs_avg_pct: f64,
}

pub fn compute_rhythm_stats(word_counts: &[u64]) -> RhythmStats {
    let count = word_counts.len();
    if count == 0 {
        return RhythmStats::default();
    }
    let total_words: u64 = word_counts.iter().sum();
    let max_words = word_counts.iter().copied().max().unwrap_or(0);
    let avg_words = total_words as f64 / count as f64;
    let median_words = compute_median(word_counts);
    RhythmStats {
        count,
        total_words,
        avg_words,
        median_words,
        max_words,
    }
}

pub fn rhythm_item_info(words: u64, stats: RhythmStats) -> RhythmItemInfo {
    let share_pct = if stats.total_words > 0 {
        (words as f64 / stats.total_words as f64) * 100.0
    } else {
        0.0
    };
    let vs_avg_pct = if stats.avg_words > 0.0 {
        ((words as f64 - stats.avg_words) / stats.avg_words) * 100.0
    } else {
        0.0
    };
    RhythmItemInfo {
        share_pct,
        vs_avg_pct,
    }
}

/// Formats a percentage share without a `%` suffix (`"0"` for zero, `"0.4"` below 10, `"12"` at or above 10).
pub fn format_share_pct(pct: f64) -> String {
    if pct <= 0.0 {
        "0".to_owned()
    } else if pct < 10.0 {
        format!("{pct:.1}")
    } else {
        format!("{}", pct.round() as i64)
    }
}

/// Formats a signed percentage delta vs average (`+24%`, `-18%`, `0%`).
pub fn format_delta_pct(delta_pct: f64) -> String {
    let rounded = delta_pct.round() as i64;
    if rounded > 0 {
        format!("+{rounded}%")
    } else if rounded < 0 {
        format!("{rounded}%")
    } else {
        "0%".to_owned()
    }
}

pub fn compute_median(values: &[u64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        sorted[mid] as f64
    } else {
        (sorted[mid - 1] as f64 + sorted[mid] as f64) / 2.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LengthBin {
    pub min_words: u64,
    pub max_words: u64,
    pub count: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LengthDistribution {
    pub bins: Vec<LengthBin>,
    pub mean: f64,
    pub median: f64,
    pub total_entries: usize,
    pub max_count: usize,
}

/// Auto-bins document word counts into 5–7 clean buckets for a length
/// distribution histogram, alongside mean and median.
pub fn build_length_distribution(word_counts: &[u64]) -> LengthDistribution {
    let total_entries = word_counts.len();
    if total_entries == 0 {
        return LengthDistribution::default();
    }
    let sum: u64 = word_counts.iter().sum();
    let mean = sum as f64 / total_entries as f64;
    let median = compute_median(word_counts);
    let min_val = word_counts.iter().copied().min().unwrap_or(0);
    let max_val = word_counts.iter().copied().max().unwrap_or(0);

    if min_val == max_val {
        return LengthDistribution {
            bins: vec![LengthBin {
                min_words: min_val,
                max_words: max_val,
                count: total_entries,
            }],
            mean,
            median,
            total_entries,
            max_count: total_entries,
        };
    }

    const STEPS: &[u64] = &[
        10, 25, 50, 100, 200, 250, 500, 1_000, 2_000, 2_500, 5_000, 10_000, 20_000, 25_000, 50_000,
        100_000, 250_000, 500_000,
    ];
    let step = STEPS
        .iter()
        .copied()
        .find(|&s| {
            let start = (min_val / s) * s;
            let span = max_val.saturating_sub(start) + 1;
            let count = span.div_ceil(s);
            (4..=7).contains(&count)
        })
        .unwrap_or_else(|| {
            let raw = (max_val - min_val).div_ceil(6).max(1);
            if raw >= 100 {
                raw.div_ceil(50) * 50
            } else {
                raw
            }
        });

    let origin = (min_val / step) * step;
    let bin_count = ((max_val.saturating_sub(origin) + 1).div_ceil(step) as usize).clamp(1, 7);
    let mut bins: Vec<LengthBin> = (0..bin_count)
        .map(|i| {
            let lo = origin + i as u64 * step;
            let hi = if i + 1 == bin_count {
                max_val.max(lo + step - 1)
            } else {
                lo + step - 1
            };
            LengthBin {
                min_words: lo,
                max_words: hi,
                count: 0,
            }
        })
        .collect();

    for &w in word_counts {
        let idx = ((w.saturating_sub(origin)) / step) as usize;
        let clamped = idx.min(bins.len() - 1);
        bins[clamped].count += 1;
    }

    let max_count = bins.iter().map(|b| b.count).max().unwrap_or(0);
    LengthDistribution {
        bins,
        mean,
        median,
        total_entries,
        max_count,
    }
}

/// Compact human-readable bucket bound (`500`, `1.5k`, `12k`).
pub fn compact_bound(v: u64) -> String {
    if v >= 10_000 {
        format!("{}k", v / 1_000)
    } else if v >= 1_000 {
        if v.is_multiple_of(1_000) {
            format!("{}k", v / 1_000)
        } else {
            format!("{:.1}k", v as f64 / 1_000.0)
        }
    } else {
        v.to_string()
    }
}

/// Estimated reading time (CJK-aware blended reading speed).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReadingTime {
    pub total_minutes: u64,
    pub hours: u64,
    pub minutes: u64,
}

/// Estimates reading duration from `words` and `chars` (`dr_text::TextMetrics`).
///
/// In `prose_metrics`, CJK ideographs count as 1 word each (`chars / words` ≈ 1–1.5,
/// read at ~400 words/min) while Latin words average 5–6 chars (`chars / words` ≈ 5–6,
/// read at ~250 words/min). Mixed text blends smoothly between the two rates.
pub fn estimate_reading_time(words: u64, chars: u64) -> ReadingTime {
    if words == 0 {
        return ReadingTime::default();
    }
    let ratio = if chars > 0 {
        chars as f64 / words as f64
    } else {
        5.0
    };
    let rate = if ratio <= 2.2 {
        400.0
    } else if ratio >= 4.2 {
        250.0
    } else {
        400.0 - ((ratio - 2.2) / 2.0) * 150.0
    };
    let total_minutes = (words as f64 / rate).ceil().max(1.0) as u64;
    ReadingTime {
        total_minutes,
        hours: total_minutes / 60,
        minutes: total_minutes % 60,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dr_workspace::commands::stats::DayWords;

    #[test]
    fn calendar_dates_and_weekdays_are_accurate() {
        assert_eq!(weekday("2024-01-01"), 0); // Monday
        assert_eq!(weekday("2026-11-08"), 6); // Sunday
        assert_eq!(day_of_number(day_number("2024-02-29") + 1), "2024-03-01");
        assert_eq!(heatmap_start("2026-11-08"), "2025-11-03");
        assert_eq!(weekday(&heatmap_start("2026-11-08")), 0);
        assert_eq!(short_month("2026-11-01", Locale::En), "Nov");
        assert_eq!(short_month("2026-11-01", Locale::ZhCn), "11月");
    }

    #[test]
    fn daily_series_merges_live_today_and_computes_kpis() {
        let days_out = WritingDaysOut {
            days: vec![
                DayWords {
                    day: "2026-11-04".into(),
                    words: 500,
                },
                DayWords {
                    day: "2026-11-05".into(),
                    words: 1200,
                },
                DayWords {
                    day: "2026-11-06".into(),
                    words: 800,
                },
                DayWords {
                    day: "2026-11-07".into(),
                    words: 0,
                },
                DayWords {
                    day: "2026-11-08".into(),
                    words: 200,
                },
            ],
            today: 200,
            mine_today: 100,
            week: 2700,
            active_days: 4,
            streak: 1,
            streak_before: 0,
            daily_word_target: Some(600),
        };

        // Live device has 450 words today instead of stored 100 -> total today = 100 + 450 = 550.
        let series = build_daily_series(&days_out, "2026-11-08", Some(450));
        assert_eq!(series.len(), 371);
        assert_eq!(series.last().unwrap(), &("2026-11-08".to_owned(), 550));

        let kpis = compute_writing_kpis(&series);
        assert_eq!(kpis.today_words, 550);
        assert_eq!(kpis.week_words, 500 + 1200 + 800 + 550);
        assert_eq!(kpis.active_days_30, 4);
        assert_eq!(kpis.current_streak, 1);
        assert_eq!(kpis.longest_streak, 3);
        assert_eq!(kpis.best_day, Some(("2026-11-05".to_owned(), 1200)));
    }

    #[test]
    fn rolling_average_7_and_target_hit_rate_are_exact() {
        let start = day_number("2026-10-01");
        let series: Vec<(String, u64)> = (0..40)
            .map(|i| {
                let words = if i >= 33 { 700 } else { 0 };
                (day_of_number(start + i), words)
            })
            .collect();

        let trend = build_daily_trend(&series, TrendRange::D30, Some(600));
        assert_eq!(trend.points.len(), 30);
        assert_eq!(trend.hit_days, 7);
        assert_eq!(trend.total_days, 30);
        // Last point has 7 consecutive days of 700 -> rolling avg == 700.0.
        let last = trend.points.last().unwrap();
        assert!((last.rolling_avg_7 - 700.0).abs() < 1e-6);
        assert!(last.hit_target);
        // First active day (index 23 in 30d slice) has 1/7 of 700 == 100.0.
        assert!((trend.points[23].rolling_avg_7 - 100.0).abs() < 1e-6);
    }

    #[test]
    fn cumulative_burnup_reconstructs_and_projects_eta() {
        let start = day_number("2026-10-20");
        // 14 days of 500 words each -> pace = 500/day, total = 7000.
        let series: Vec<(String, u64)> = (0..14).map(|i| (day_of_number(start + i), 500)).collect();

        let cum = build_cumulative_series(&series, 10_000, TrendRange::D30, Some(15_000));
        assert_eq!(cum.points.len(), 14);
        assert_eq!(cum.points.last().unwrap().total_words, 10_000);
        // 13 earlier steps subtracted 500 each -> first day ends at 10000 - 13*500 = 3500.
        assert_eq!(cum.points.first().unwrap().total_words, 3_500);
        assert_eq!(cum.net_gain, 6_500);
        match cum.eta {
            Some(ProjectedEta::Days {
                days,
                ref date,
                pace_per_day,
            }) => {
                assert_eq!(days, 10); // (15000 - 10000) / 500
                assert!((pace_per_day - 500.0).abs() < 1e-6);
                assert_eq!(date, &day_of_number(start + 13 + 10));
            }
            other => panic!("expected Days ETA, got {other:?}"),
        }

        // Target already reached:
        let reached = build_cumulative_series(&series, 15_000, TrendRange::D30, Some(15_000));
        assert_eq!(reached.eta, Some(ProjectedEta::TargetReached));

        // Zero recent pace:
        let idle: Vec<(String, u64)> = (0..30).map(|i| (day_of_number(start + i), 0)).collect();
        let no_pace = build_cumulative_series(&idle, 2_000, TrendRange::D30, Some(10_000));
        assert_eq!(no_pace.eta, Some(ProjectedEta::NoPace));
    }

    #[test]
    fn cumulative_burnup_floors_at_zero_when_deltas_exceed_current_total() {
        let start = day_number("2026-11-01");
        let series = vec![
            (day_of_number(start), 1_000),
            (day_of_number(start + 1), 1_000),
            (day_of_number(start + 2), 1_000),
        ];
        // Suppose author deleted text so current total is only 500.
        let cum = build_cumulative_series(&series, 500, TrendRange::D30, None);
        assert_eq!(cum.points[2].total_words, 500);
        assert_eq!(cum.points[1].total_words, 0);
        assert_eq!(cum.points[0].total_words, 0);
    }

    #[test]
    fn weekday_distribution_identifies_strongest_day_without_empty_year_dilution() {
        // 2026-11-02 is Monday; build 2 weeks where Wednesdays have 1000 words and Fridays 400.
        let mon = day_number("2026-11-02");
        let mut series = Vec::new();
        // Leading 100 empty days should not dilute averages.
        for i in -100..14 {
            let d = day_of_number(mon + i);
            let words = if i >= 0 {
                match weekday(&d) {
                    2 => 1000, // Wed
                    4 => 400,  // Fri
                    _ => 0,
                }
            } else {
                0
            };
            series.push((d, words));
        }
        let stats = build_weekday_stats(&series);
        assert_eq!(stats.strongest, Some(2));
        assert!((stats.bins[2].avg_words - 1000.0).abs() < 1e-6);
        assert!((stats.bins[4].avg_words - 400.0).abs() < 1e-6);
        assert_eq!(stats.bins[2].active_days, 2);
    }

    #[test]
    fn length_distribution_and_rhythm_math_cover_edge_cases() {
        let counts = [200, 450, 800, 1200, 1500, 2100];
        let rhythm = compute_rhythm_stats(&counts);
        assert_eq!(rhythm.total_words, 6250);
        assert_eq!(rhythm.max_words, 2100);
        assert!((rhythm.median_words - 1000.0).abs() < 1e-6);

        let info = rhythm_item_info(1500, rhythm);
        assert!((info.share_pct - 24.0).abs() < 1e-6);
        // avg = 6250 / 6 = 1041.6667 -> (1500 - avg) / avg = +44%
        assert_eq!(format_delta_pct(info.vs_avg_pct), "+44%");
        assert_eq!(format_delta_pct(-0.2), "0%");

        let dist = build_length_distribution(&counts);
        assert_eq!(dist.total_entries, 6);
        assert!((dist.median - 1000.0).abs() < 1e-6);
        assert!((4..=7).contains(&dist.bins.len()));
        assert_eq!(dist.bins.iter().map(|b| b.count).sum::<usize>(), 6);

        // Single & equal values edge case:
        let uniform = build_length_distribution(&[500, 500, 500]);
        assert_eq!(uniform.bins.len(), 1);
        assert_eq!(uniform.bins[0].count, 3);

        // Empty edge case:
        let empty = build_length_distribution(&[]);
        assert!(empty.bins.is_empty());
    }

    #[test]
    fn reading_time_adapts_to_cjk_and_latin_text() {
        assert_eq!(estimate_reading_time(0, 0).total_minutes, 0);
        // 1000 Latin words (~5500 chars) at 250 wpm = 4 min.
        let latin = estimate_reading_time(1_000, 5_500);
        assert_eq!(latin.total_minutes, 4);
        assert_eq!((latin.hours, latin.minutes), (0, 4));
        // 1600 CJK words (~1800 chars) at 400 wpm = 4 min.
        let cjk = estimate_reading_time(1_600, 1_800);
        assert_eq!(cjk.total_minutes, 4);
        // Long document -> hours + minutes.
        let long = estimate_reading_time(20_000, 110_000);
        assert_eq!(long.total_minutes, 80);
        assert_eq!((long.hours, long.minutes), (1, 20));
    }
}
