//! What the filled statistics' charts show, worked out once for what was
//! read. A finger that scrolls the page has it drawn on every frame; the
//! year's days are not gone through for each.

use std::rc::Rc;

use dr_i18n::Locale;

use crate::{
    analytics::{
        self, CumulativeSeries, DailyTrend, HeatmapGrid, LengthDistribution, TrendRange,
        WeekdayStats, WritingKpis,
    },
    model::Live,
    v3::{Loaded, StructureSummary},
};

/// What it was worked out from.
#[derive(Clone)]
pub(crate) struct From {
    pub data: Rc<Loaded>,
    pub live: Live,
    /// This device's words today, not stored yet.
    pub mine: Option<i64>,
    pub range: TrendRange,
    pub locale: Locale,
}

impl PartialEq for From {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.data, &other.data)
            && self.mine == other.mine
            && self.range == other.range
            && self.locale == other.locale
            // What is selected changes no chart.
            && self.live.docs == other.live.docs
    }
}

pub(crate) struct Worked {
    pub from: From,
    pub kpis: WritingKpis,
    pub heatmap: Rc<HeatmapGrid>,
    pub trend: Rc<DailyTrend>,
    pub cumulative: Rc<CumulativeSeries>,
    pub weekdays: WeekdayStats,
    /// The words of each of [`Loaded::rhythm_bars`].
    pub words: Vec<u64>,
    pub lengths: LengthDistribution,
}

impl Worked {
    pub fn new(from: From, project: StructureSummary) -> Self {
        let data = &from.data;
        let series = analytics::build_daily_series(&data.days, &data.today, from.mine);
        let documents = if data.has_book {
            &data.manuscript
        } else {
            &data.documents
        };
        let words: Vec<u64> = data
            .rhythm_bars()
            .iter()
            .map(|bar| bar.effective_words(&from.live, documents))
            .collect();
        Self {
            kpis: analytics::compute_writing_kpis(&series),
            heatmap: Rc::new(analytics::build_heatmap(
                &series,
                data.daily_word_target,
                from.locale,
            )),
            trend: Rc::new(analytics::build_daily_trend(
                &series,
                from.range,
                data.daily_word_target,
            )),
            cumulative: Rc::new(analytics::build_cumulative_series(
                &series,
                project.words,
                from.range,
                data.word_target,
            )),
            weekdays: analytics::build_weekday_stats(&series),
            lengths: analytics::build_length_distribution(&words),
            words,
            from,
        }
    }
}
