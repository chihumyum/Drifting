//! The Stats visual vocabulary over v3 scopes (M07 + M20 + Universal Filled Dashboard).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dr_i18n::{I18n, Locale, Platform, keys};
use dr_ui::{
    Theme,
    components::{Button, Segmented, paper, scroll_y},
    fonts::{Role, weight},
    sand::Icon,
    style::DrStyled,
    tokens::{radius, surface},
};
use dr_workspace::Workspace;
use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, ElementId, Entity, InteractiveElement,
    IntoElement, ParentElement, Pixels, Render, SharedString, StatefulInteractiveElement, Styled,
    Task, Window, div, prelude::FluentBuilder as _, px,
};

use crate::{
    LiveWords,
    analytics::{self, TrendRange},
    charts,
    model::Live,
    sections::Ui,
    v3::{self, Loaded, RefEntry, Scope, StructureSummary},
    worked::{From, Worked},
};

pub type Open = Rc<dyn Fn(Scope, &mut Window, &mut App)>;
pub type OpenHistory = Rc<dyn Fn(String, String, &mut Window, &mut App)>;

/// Active sub-view inside the wide Filled Stats Dashboard when an entry is open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DashboardScope {
    #[default]
    Project,
    Current,
}

impl DashboardScope {
    pub const fn index(self) -> usize {
        match self {
            DashboardScope::Project => 0,
            DashboardScope::Current => 1,
        }
    }

    pub const fn from_index(idx: usize) -> Self {
        match idx {
            1 => DashboardScope::Current,
            _ => DashboardScope::Project,
        }
    }
}

/// From this width on the filled statistics are the wide dashboard. A
/// phone's Tab of charts is the same in one column, however wide the panel
/// stands.
const WIDE: f32 = 620.0;

/// Where a phone's Tab is kept, on this device alone.
const PREFS_SCOPE: &str = "stats_prefs";
const PREFS_TAB: &str = "tab";
const TAB_OVERVIEW: &str = "overview";
const TAB_CHARTS: &str = "charts";

/// How long the author stays on a page before its numbers are read behind a
/// tab that does not show: going through chapters reads none of them.
const WARM_REST: std::time::Duration = std::time::Duration::from_secs(1);

pub struct View {
    id: SharedString,
    lib: Option<Workspace>,
    pub(crate) book: String,
    scope: Scope,
    i18n: I18n,
    open: Option<Open>,
    open_history: Option<OpenHistory>,
    fill_width: Option<f32>,
    /// On a phone the charts are shown, not the overview: the two Tabs over
    /// them.
    charts_tab: bool,
    loaded: Option<Rc<Loaded>>,
    cache: std::collections::HashMap<(String, Scope), Rc<Loaded>>,
    /// What the filled charts show of `loaded` ([`Worked`]).
    worked: RefCell<Option<Rc<Worked>>>,
    mine: Option<i64>,
    task: Option<Task<()>>,
    /// Kept ready behind another tab or a closed column ([`warm`]), not
    /// shown: nothing is read again for a change until it shows.
    hidden: bool,
    /// Something changed since `loaded` was read while [`Self::hidden`].
    stale: bool,
    revision: u64,
    hovered_rhythm: Option<usize>,
    hovered_heatmap: Option<usize>,
    hovered_daily: Option<usize>,
    hovered_cumulative: Option<usize>,
    hovered_hist: Option<usize>,
    hovered_weekday: Option<usize>,
    trend_range: TrendRange,
    dashboard_scope: DashboardScope,
    heatmap_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    daily_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    cumulative_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    rendered_rhythm_readout: Rc<RefCell<String>>,
}

impl View {
    pub fn new(id: SharedString, lib: Option<Workspace>) -> Self {
        let charts_tab = lib
            .as_ref()
            .and_then(|lib| {
                let kept = lib.library().local_get(PREFS_SCOPE, PREFS_TAB);
                kept.ok().flatten()
            })
            .is_some_and(|tab| tab == TAB_CHARTS);
        Self {
            id,
            lib,
            book: String::new(),
            scope: Scope::Book,
            i18n: I18n::new(Locale::En, Platform::Mac),
            open: None,
            open_history: None,
            fill_width: None,
            charts_tab,
            loaded: None,
            cache: std::collections::HashMap::new(),
            worked: RefCell::new(None),
            mine: None,
            task: None,
            hidden: false,
            stale: false,
            revision: 0,
            hovered_rhythm: None,
            hovered_heatmap: None,
            hovered_daily: None,
            hovered_cumulative: None,
            hovered_hist: None,
            hovered_weekday: None,
            trend_range: TrendRange::D30,
            dashboard_scope: DashboardScope::Project,
            heatmap_bounds: Rc::new(Cell::new(None)),
            daily_bounds: Rc::new(Cell::new(None)),
            cumulative_bounds: Rc::new(Cell::new(None)),
            rendered_rhythm_readout: Rc::new(RefCell::new(String::new())),
        }
    }

    pub fn loaded(&self) -> Option<&Loaded> {
        self.loaded.as_deref()
    }

    /// What the charts show of `data`: worked out again when anything it
    /// comes from changed, not for a page scrolled.
    fn worked(&self, data: &Rc<Loaded>, live: &Live) -> Rc<Worked> {
        let from = From {
            data: data.clone(),
            live: live.clone(),
            mine: self.mine,
            range: self.trend_range,
            locale: self.i18n.locale(),
        };
        let mut worked = self.worked.borrow_mut();
        if let Some(worked) = worked.as_ref().filter(|worked| worked.from == from) {
            return worked.clone();
        }
        let project = self.live_project_structure(data, live);
        worked.insert(Rc::new(Worked::new(from, project))).clone()
    }

    /// How many times the tab asked for its numbers (for tests).
    pub fn reads(&self) -> u64 {
        self.revision
    }

    pub fn hovered_rhythm(&self) -> Option<usize> {
        self.hovered_rhythm
    }

    /// Which part of the filled dashboard's heat map, daily, cumulative,
    /// word count and weekday charts is being read.
    pub fn hovered_parts(&self) -> [Option<usize>; 5] {
        [
            self.hovered_heatmap,
            self.hovered_daily,
            self.hovered_cumulative,
            self.hovered_hist,
            self.hovered_weekday,
        ]
    }

    pub fn rendered_rhythm_readout(&self) -> String {
        self.rendered_rhythm_readout.borrow().clone()
    }

    pub fn trend_range(&self) -> TrendRange {
        self.trend_range
    }

    pub fn dashboard_scope(&self) -> DashboardScope {
        self.dashboard_scope
    }

    pub fn set_trend_range(&mut self, range: TrendRange, cx: &mut Context<Self>) {
        if self.trend_range != range {
            self.trend_range = range;
            self.hovered_daily = None;
            self.hovered_cumulative = None;
            cx.notify();
        }
    }

    pub fn set_dashboard_scope(&mut self, scope: DashboardScope, cx: &mut Context<Self>) {
        if self.dashboard_scope != scope {
            self.dashboard_scope = scope;
            self.clear_hovers();
            cx.notify();
        }
    }

    /// Whether what a chart says stays as it is when the pointer comes to a
    /// bar or goes. A phone asks with a tap: the finger lifted, it stays, and
    /// a chart scrolled under where a finger came down is not asked.
    fn stays(came: bool, cx: &gpui::App) -> bool {
        dr_ui::touch::is_phone(cx) && (!came || dr_ui::scroll_activity::is_scrolling(cx))
    }

    pub(crate) fn set_hovered_rhythm(&mut self, idx: usize, hovered: bool, cx: &mut Context<Self>) {
        if Self::stays(hovered, cx) {
            return;
        }
        let next = if hovered {
            Some(idx)
        } else if self.hovered_rhythm == Some(idx) {
            None
        } else {
            return;
        };
        if self.hovered_rhythm != next {
            self.hovered_rhythm = next;
            cx.notify();
        }
    }

    pub(crate) fn set_hovered_heatmap(&mut self, idx: Option<usize>, cx: &mut Context<Self>) {
        if Self::stays(idx.is_some(), cx) {
            return;
        }
        if self.hovered_heatmap != idx {
            self.hovered_heatmap = idx;
            cx.notify();
        }
    }

    pub(crate) fn set_hovered_daily(&mut self, idx: Option<usize>, cx: &mut Context<Self>) {
        if Self::stays(idx.is_some(), cx) {
            return;
        }
        if self.hovered_daily != idx {
            self.hovered_daily = idx;
            cx.notify();
        }
    }

    pub(crate) fn set_hovered_cumulative(&mut self, idx: Option<usize>, cx: &mut Context<Self>) {
        if Self::stays(idx.is_some(), cx) {
            return;
        }
        if self.hovered_cumulative != idx {
            self.hovered_cumulative = idx;
            cx.notify();
        }
    }

    pub(crate) fn set_hovered_hist(&mut self, idx: usize, hovered: bool, cx: &mut Context<Self>) {
        if Self::stays(hovered, cx) {
            return;
        }
        let next = if hovered {
            Some(idx)
        } else if self.hovered_hist == Some(idx) {
            None
        } else {
            return;
        };
        if self.hovered_hist != next {
            self.hovered_hist = next;
            cx.notify();
        }
    }

    pub(crate) fn set_hovered_weekday(
        &mut self,
        idx: usize,
        hovered: bool,
        cx: &mut Context<Self>,
    ) {
        if Self::stays(hovered, cx) {
            return;
        }
        let next = if hovered {
            Some(idx)
        } else if self.hovered_weekday == Some(idx) {
            None
        } else {
            return;
        };
        if self.hovered_weekday != next {
            self.hovered_weekday = next;
            cx.notify();
        }
    }

    fn clear_hovers(&mut self) {
        self.hovered_rhythm = None;
        self.hovered_heatmap = None;
        self.hovered_daily = None;
        self.hovered_cumulative = None;
        self.hovered_hist = None;
        self.hovered_weekday = None;
    }

    pub(crate) fn set_mine(&mut self, mine: Option<i64>, cx: &mut Context<Self>) {
        if self.mine != mine {
            self.mine = mine;
            cx.notify();
        }
    }

    pub(crate) fn set_open_history(&mut self, open_history: Option<OpenHistory>) {
        self.open_history = open_history;
    }

    pub fn set_fill_width(&mut self, width: Option<f32>, cx: &mut Context<Self>) {
        if self.fill_width != width {
            self.fill_width = width;
            self.clear_hovers();
            cx.notify();
        }
    }

    /// The overview (`false`) or the charts, on a phone; kept for the next
    /// time.
    pub fn set_charts_tab(&mut self, charts: bool, cx: &mut Context<Self>) {
        if self.charts_tab == charts {
            return;
        }
        self.charts_tab = charts;
        self.clear_hovers();
        if let Some(lib) = &self.lib {
            let tab = if charts { TAB_CHARTS } else { TAB_OVERVIEW };
            let _ = lib.library().local_set(PREFS_SCOPE, PREFS_TAB, tab, None);
        }
        cx.notify();
    }

    pub fn charts_tab(&self) -> bool {
        self.charts_tab
    }

    /// The row over a phone's statistics: this page's in short, or the
    /// charts.
    fn phone_tabs(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        use keys::v5_stats;
        let rail = theme.density.rail();
        let view = cx.entity();
        let word = |key| SharedString::from(self.i18n.t(key).to_owned());
        div()
            .relative()
            .flex_none()
            .h(px(rail.header_height(theme.scale)))
            .px(px(rail.pad_x))
            .flex()
            .items_center()
            .child(
                Segmented::new(
                    ElementId::Name(format!("{}-tabs", self.id).into()),
                    [word(v5_stats::OVERVIEW), word(v5_stats::CHARTS)],
                    usize::from(self.charts_tab),
                )
                .on_change(move |ix, _, cx| {
                    view.update(cx, |v, cx| v.set_charts_tab(ix == 1, cx));
                }),
            )
            // A tap in it counts while the page still coasts.
            .child(dr_ui::touch::fixed())
            .into_any_element()
    }

    pub fn show(
        &mut self,
        book: &str,
        scope: Scope,
        locale: Locale,
        platform: Platform,
        open: Option<Open>,
        cx: &mut Context<Self>,
    ) {
        self.open = open;
        self.hidden = false;
        self.sync(book, scope, locale, platform, cx);
        if std::mem::take(&mut self.stale) {
            self.reload_now(cx);
        }
    }

    /// [`Self::sync`] while the tab does not show: what was read of this
    /// page before stays ready as it was, and a page not read yet is read
    /// once, after the author has stayed on it for [`WARM_REST`].
    fn keep_warm(
        &mut self,
        book: &str,
        scope: Scope,
        locale: Locale,
        platform: Platform,
        cx: &mut Context<Self>,
    ) {
        self.hidden = true;
        if !self.follow(book, scope, locale, platform) {
            return;
        }
        self.stale = true;
        // A read under way was for the page before: dropped, it never lands.
        self.task = None;
        if self
            .cache
            .contains_key(&(self.book.clone(), self.scope.clone()))
        {
            return;
        }
        self.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(WARM_REST).await;
            this.update(cx, |v, cx| {
                // Shown meanwhile: it read for itself.
                if v.hidden && std::mem::take(&mut v.stale) {
                    v.reload_now(cx);
                }
            })
            .ok();
        }));
    }

    pub fn sync(
        &mut self,
        book: &str,
        scope: Scope,
        locale: Locale,
        platform: Platform,
        cx: &mut Context<Self>,
    ) {
        if self.follow(book, scope, locale, platform) {
            // The first nonempty book also enters here. A failed read
            // notifies the window with no data and no pending task. Do not
            // let that redraw retry it forever. Changes to the book or scope
            // and store events can still request a fresh read.
            self.stale = false;
            self.reload_now(cx);
        }
    }

    /// Turns to `scope` of `book`, with what was read of it before if
    /// anything was. Whether that is another page than the one it was on.
    fn follow(&mut self, book: &str, scope: Scope, locale: Locale, platform: Platform) -> bool {
        self.i18n = I18n::new(locale, platform);
        let book_changed = self.book != book;
        if !book_changed && self.scope == scope {
            return false;
        }
        self.book = book.into();
        self.scope = scope.clone();
        self.clear_hovers();
        if book_changed {
            self.dashboard_scope = DashboardScope::Project;
            self.mine = None;
        }
        if let Some(cached) = self.cache.get(&(self.book.clone(), scope)).cloned() {
            self.loaded = Some(cached);
        } else if book_changed {
            self.loaded = None;
        }
        true
    }

    pub(crate) fn release(&mut self) {
        self.revision += 1;
        self.task = None;
        self.lib = None;
    }

    /// The book, its text or its writing days changed.
    pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
        if self.hidden {
            self.stale = true;
        } else {
            self.reload_inner(false, cx);
        }
    }

    fn reload_now(&mut self, cx: &mut Context<Self>) {
        self.reload_inner(true, cx);
    }

    fn reload_inner(&mut self, immediate: bool, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.clone() else {
            return;
        };
        if self.book.is_empty() {
            return;
        }
        let counter = cx
            .try_global::<crate::Hub>()
            .map(|h| std::sync::Arc::clone(&h.in_flight));
        self.revision += 1;
        let revision = self.revision;
        let (book, scope) = (self.book.clone(), self.scope.clone());
        self.task = Some(cx.spawn(async move |this, cx| {
            if !immediate {
                // Coalesce a burst of prose/index/book events; a newer request
                // cancels this task and cannot receive this request's result.
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(300))
                    .await;
            }
            let scope_key = scope.clone();
            let book_key = book.clone();
            let guard = counter.as_ref().map(crate::LoadGuard::enter);
            let result = cx
                .background_executor()
                .spawn(async move {
                    let _guard = guard;
                    let out = v3::load(&lib, &book, scope);
                    drop(lib);
                    out
                })
                .await;
            this.update(cx, |v, cx| {
                if v.revision != revision {
                    return;
                }
                v.task = None;
                match result {
                    Ok(data) => {
                        let data = Rc::new(data);
                        if v.cache.len() >= 32
                            && !v.cache.contains_key(&(book_key.clone(), scope_key.clone()))
                        {
                            v.cache.retain(|(b, _), _| b == &v.book);
                        }
                        v.cache.insert((book_key, scope_key), data.clone());
                        v.loaded = Some(data);
                    }
                    Err(error) => {
                        v.loaded = None;
                        log::warn!("v3 stats: {error}");
                    }
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// The day `secs` was on this computer's clock.
    fn format_unix_date(secs: i64) -> String {
        let at = crate::clock::local(secs);
        format!("{:04}-{:02}-{:02}", at.year, at.month, at.day)
    }

    fn format_bytes(bytes: i64) -> String {
        let b = bytes.max(0) as f64;
        if b < 1024.0 {
            format!("{bytes} B")
        } else if b < 1024.0 * 1024.0 {
            format!("{:.1} KB", b / 1024.0)
        } else {
            format!("{:.2} MB", b / (1024.0 * 1024.0))
        }
    }

    fn status_label(&self, raw: &str) -> SharedString {
        use keys::editor_top_bar::status as st;
        match raw {
            "draft" => self.i18n.t(st::DRAFT).into(),
            "finished" => self.i18n.t(st::FINISHED).into(),
            "discarded" => self.i18n.t(st::DISCARDED).into(),
            "drifting" => self.i18n.t(st::DRIFTING).into(),
            "resting" => self.i18n.t(st::RESTING).into(),
            other => other.to_owned().into(),
        }
    }

    fn live_entry_structure(&self, data: &Loaded, live: &Live) -> StructureSummary {
        let mut s = data.entry_structure.unwrap_or_default();
        if let Some(m) = v3::total(&data.documents, live) {
            s.words = m.words;
            s.chars = m.chars;
        }
        s
    }

    fn live_project_structure(&self, data: &Loaded, live: &Live) -> StructureSummary {
        let mut s = data.project_structure;
        if data.has_book
            && let Some(m) = data.book_words(live)
        {
            s.words = m.words;
            s.chars = m.chars;
        }
        s
    }

    /// The words of each of `bars`, the editor's own where it has them open.
    fn bar_words(bars: &[v3::ChapterBar], live: &Live) -> Vec<u64> {
        bars.iter().map(|bar| bar.effective_words(live)).collect()
    }

    fn ref_rows(&self, ui: &Ui<'_>, prefix: &str, items: &[RefEntry]) -> Vec<AnyElement> {
        let p = ui.theme.palette;
        if items.is_empty() {
            return vec![
                ui.small(ui.t(keys::v5_stats::UNREFERENCED_NOTE))
                    .into_any_element(),
            ];
        }
        items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let open = self.open.clone();
                let eid = item.entry_id.clone();
                let row_label = if item.title.trim().is_empty() {
                    ui.t(keys::k4_book::UNTITLED_ENTRY)
                } else {
                    item.title.clone().into()
                };
                let count_str = ui.n(i64::from(item.count));
                div()
                    .id(ui.id(&format!("{prefix}-{i}-{}", item.entry_id)))
                    .rounded(px(radius::SM))
                    .px(px(4.0))
                    .py(px(2.0))
                    .hover(move |st| st.bg(p.wash_hover()))
                    .when_some(open, move |el, open| {
                        el.cursor_pointer().on_click(move |_, window, cx| {
                            open(
                                Scope::Entry {
                                    id: eid.clone(),
                                    module: None,
                                },
                                window,
                                cx,
                            )
                        })
                    })
                    .child(ui.row(row_label, count_str))
                    .into_any_element()
            })
            .collect()
    }

    fn ref_list(
        &self,
        ui: &Ui<'_>,
        prefix: &str,
        title: SharedString,
        items: &[RefEntry],
    ) -> AnyElement {
        ui.section(Some(title))
            .children(self.ref_rows(ui, prefix, items))
            .into_any_element()
    }

    fn completion_bar(&self, ui: &Ui<'_>, data: &Loaded) -> Option<AnyElement> {
        use keys::{right_sidebar::stats, v5_stats};
        let p = ui.theme.palette;
        let comp = &data.completion;
        let active_total = comp.finished + comp.draft + comp.other;
        if active_total == 0 && comp.discarded == 0 {
            return None;
        }
        let denom = (active_total + comp.discarded).max(1) as f32;
        let mut bar = div()
            .w_full()
            .h(px(6.0))
            .rounded(px(radius::MD))
            .overflow_hidden()
            .bg(p.hairline())
            .flex()
            .flex_row();
        if comp.finished > 0 {
            bar = bar.child(
                div()
                    .h_full()
                    .w(gpui::relative(comp.finished as f32 / denom))
                    .bg(p.accent.solid()),
            );
        }
        if comp.draft + comp.other > 0 {
            bar = bar.child(
                div()
                    .h_full()
                    .w(gpui::relative((comp.draft + comp.other) as f32 / denom))
                    .bg(p.ink(3).alpha(0.45)),
            );
        }
        if comp.discarded > 0 {
            bar = bar.child(
                div()
                    .h_full()
                    .w(gpui::relative(comp.discarded as f32 / denom))
                    .bg(p.ink(4).alpha(0.35)),
            );
        }
        let finished_count = ui.fmt(v5_stats::ENTRIES_COUNT, &[("count", &comp.finished)]);
        let draft_count = ui.fmt(
            v5_stats::ENTRIES_COUNT,
            &[("count", &(comp.draft + comp.other))],
        );
        let mut summary_line = format!(
            "{} {} · {} {}",
            self.status_label("finished"),
            finished_count,
            self.status_label("draft"),
            draft_count,
        );
        if comp.discarded > 0 {
            summary_line.push(' ');
            summary_line.push_str(&ui.fmt(stats::DISCARDED_PAREN, &[("count", &comp.discarded)]));
        }
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(bar)
                .child(ui.small(summary_line))
                .into_any_element(),
        )
    }

    fn render_material(&self, ui: &Ui<'_>, data: &Loaded) -> Vec<AnyElement> {
        use keys::right_sidebar::stats;
        let p = ui.theme.palette;
        let Some(mat) = &data.material else {
            return Vec::new();
        };
        let mut sections: Vec<AnyElement> = Vec::new();
        let kind_label = match mat.kind.as_str() {
            "image" => ui.t(keys::v5_files::KIND_IMAGE),
            "pdf" => ui.t(keys::v5_files::KIND_PDF),
            other => other.to_owned().into(),
        };
        let mut coords = ui
            .section(Some(ui.t(stats::MATERIAL_COORDINATES)))
            .child(ui.row(ui.t(stats::NAME), data.title.clone()))
            .child(ui.row(ui.t(stats::FILE_TYPE), kind_label));
        if let Some(ts) = mat.created_at {
            coords = coords.child(ui.row(ui.t(stats::CREATED), Self::format_unix_date(ts)));
        }
        coords = coords.child(ui.row(ui.t(stats::OPEN_COMMENTS), ui.n(mat.open_comments as i64)));
        sections.push(coords.into_any_element());

        let mut file_sec = ui
            .section(Some(ui.t(stats::MATERIAL_FILE)))
            .child(ui.row(ui.t(stats::FILE_TYPE), mat.mime.clone()))
            .child(ui.row(ui.t(stats::FILE_SIZE), Self::format_bytes(mat.size_bytes)));
        if let (Some(w), Some(h)) = (mat.width, mat.height) {
            file_sec = file_sec.child(ui.row(ui.t(stats::DIMENSIONS), format!("{w} × {h} px")));
        }
        sections.push(file_sec.into_any_element());

        let mut embeds = ui.section(Some(ui.t(stats::EMBEDDED_MATERIALS)));
        if mat.usages.is_empty() {
            embeds = embeds.child(ui.small(ui.t(keys::v5_stats::UNREFERENCED_NOTE)));
        } else {
            for (idx, (eid, etitle)) in mat.usages.iter().enumerate() {
                let open = self.open.clone();
                let eid_click = eid.clone();
                let label: SharedString = if etitle.trim().is_empty() {
                    ui.t(keys::k4_book::UNTITLED_ENTRY)
                } else {
                    etitle.clone().into()
                };
                embeds = embeds.child(
                    div()
                        .id(ui.id(&format!("mat-use-{idx}-{eid}")))
                        .rounded(px(radius::SM))
                        .px(px(4.0))
                        .py(px(2.0))
                        .hover(move |st| st.bg(p.wash_hover()))
                        .when_some(open, move |el, open| {
                            el.cursor_pointer().on_click(move |_, window, cx| {
                                open(
                                    Scope::Entry {
                                        id: eid_click.clone(),
                                        module: None,
                                    },
                                    window,
                                    cx,
                                )
                            })
                        })
                        .child(
                            div()
                                .font_role(Role::Ui)
                                .type_px(ui.theme.scale.secondary, ui.theme.scale.line_body)
                                .text_color(p.ink(1).solid())
                                .child(label),
                        ),
                );
            }
        }
        sections.push(embeds.into_any_element());
        sections
    }

    fn render_rail_book_charts(
        &self,
        ui: &Ui<'_>,
        data: &Loaded,
        live: &Live,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        use keys::right_sidebar::stats;
        let mut sections: Vec<AnyElement> = Vec::new();

        // 1. Completion distribution stacked bar
        if let Some(comp_el) = self.completion_bar(ui, data) {
            sections.push(
                ui.section(Some(ui.t(stats::COMPLETION)))
                    .child(comp_el)
                    .into_any_element(),
            );
        }

        // 2. Group rhythm
        if !data.group_rhythm.is_empty() {
            let total_group_words: u64 = data.group_rhythm.iter().map(|g| g.words).sum();
            let mut sec = ui.section(Some(ui.t(keys::v5_stats::GROUP_RHYTHM)));
            for (idx, g) in data.group_rhythm.iter().enumerate() {
                let frac = if total_group_words > 0 {
                    g.words as f32 / total_group_words as f32
                } else {
                    0.0
                };
                let pct = (frac * 100.0).round() as u32;
                let gname = if g.title.trim().is_empty() {
                    ui.t(keys::k4_book::UNTITLED_ENTRY).to_string()
                } else {
                    g.title.clone()
                };
                let open = self.open.clone();
                let gid = g.id.clone();
                sec = sec.child(
                    div()
                        .id(ui.id(&format!("group-{idx}-{}", g.id)))
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .when_some(open, move |el, open| {
                            el.cursor_pointer().on_click(move |_, window, cx| {
                                open(
                                    Scope::Entry {
                                        id: gid.clone(),
                                        module: None,
                                    },
                                    window,
                                    cx,
                                )
                            })
                        })
                        .child(ui.row(gname, format!("{} · {pct}%", ui.words(g.words))))
                        .child(ui.stroke(&format!("grp-bar-{idx}"), frac, None)),
                );
            }
            sections.push(sec.into_any_element());
        }

        // 3. Upgraded interactive Length Rhythm (full-height hit columns, dashed avg line, hover readout)
        let bars = data.rhythm_bars();
        if !bars.is_empty() {
            sections.push(charts::render_length_rhythm(
                ui,
                bars,
                &Self::bar_words(bars, live),
                &[],
                self.hovered_rhythm,
                None,
                false,
                self.open.clone(),
                |raw| self.status_label(raw),
                &self.rendered_rhythm_readout,
                cx,
            ));
        }

        sections
    }

    fn render_rail_entry_structure(
        &self,
        ui: &Ui<'_>,
        summary: StructureSummary,
        shape: Option<dr_text::ProseShape>,
    ) -> AnyElement {
        use keys::{k4_pages, right_sidebar::stats, v5_stats};
        let rt = analytics::estimate_reading_time(summary.words, summary.chars);
        let h_summary = format!(
            "{} {} · {} {} · {} {}",
            ui.t(k4_pages::H1),
            summary.headings.h1,
            ui.t(k4_pages::H2),
            summary.headings.h2,
            ui.t(k4_pages::H3),
            summary.headings.h3,
        );
        // Sentences and the share of dialogue are `prose.shape`'s (one
        // reading of the prose, `dr_text::prose_shape`), as 0.1's rows.
        let paragraphs = match shape {
            Some(shape) => ui
                .row(
                    ui.t(stats::PARAGRAPH_SENTENCE),
                    ui.fmt(
                        stats::PARAGRAPH_SENTENCE_VALUE,
                        &[
                            ("paragraphs", &summary.paragraphs),
                            ("sentences", &shape.sentences),
                        ],
                    ),
                )
                .debug_selector(|| "stats-paragraph-sentence".into()),
            None => ui.row(
                ui.t(v5_stats::PARAGRAPHS_COUNT),
                ui.n(summary.paragraphs as i64),
            ),
        };
        let dialogue = shape.map(|shape| {
            ui.row(
                ui.t(stats::DIALOGUE_RATIO),
                format!("{}%", (shape.dialogue * 100.0).round() as i64),
            )
            .debug_selector(|| "stats-dialogue-ratio".into())
        });
        ui.section(Some(ui.t(v5_stats::STRUCTURE_DENSITY)))
            .child(paragraphs)
            .children(dialogue)
            .child(ui.row(
                ui.t(v5_stats::AVG_PARAGRAPH),
                if summary.paragraphs > 0 {
                    ui.words(summary.avg_paragraph_words())
                } else {
                    "—".into()
                },
            ))
            .child(ui.row(ui.t(v5_stats::HEADINGS_COUNT), h_summary))
            .child(ui.row(
                ui.t(v5_stats::READING_TIME),
                charts::format_reading_time(ui, rt),
            ))
            .into_any_element()
    }

    fn render_entry_extras(&self, ui: &Ui<'_>, data: &Loaded) -> Vec<AnyElement> {
        use keys::{right_sidebar::stats, v5_fill, v5_stats};
        let p = ui.theme.palette;
        let mut sections: Vec<AnyElement> = Vec::new();

        if let Some(coords) = &data.coordinates {
            let mut sec = ui.section(Some(ui.t(v5_stats::ENTRY_COORDINATES)));
            if let Some(tpl) = &coords.template_name {
                sec = sec.child(ui.row(ui.t(stats::NAME), tpl.clone()));
            }
            if let Some(parent) = &coords.parent_title {
                sec = sec.child(ui.row(ui.t(v5_fill::LIVES_IN), parent.clone()));
            }
            if let Some(st) = &coords.status {
                sec = sec.child(ui.row(ui.t(stats::COMPLETION), self.status_label(st)));
            }
            if let Some(pos) = coords.book_position {
                sec = sec.child(ui.row(ui.t(v5_stats::PROJECT_OVERVIEW), format!("#{pos}")));
            }
            if let Some(ts) = coords.updated_at {
                sec = sec.child(ui.row(ui.t(stats::UPDATED), Self::format_unix_date(ts)));
            }
            sections.push(sec.into_any_element());
        }

        if let Some(sub) = &data.subtree {
            let mut sec = ui
                .section(Some(ui.t(v5_stats::CHILDREN_AGGREGATE)))
                .child(ui.row(
                    ui.t(keys::k4_book::ENTRY_TOTAL),
                    ui.n(sub.child_count as i64),
                ))
                .child(ui.row(ui.t(keys::k4_book::ENTRY_WORDS), ui.words(sub.total_words)))
                .child(ui.row(
                    ui.t(stats::REFERENCES),
                    format!("{} / {}", sub.appeared_count, sub.child_count),
                ));
            if !sub.unappeared.is_empty() {
                sec = sec.child(ui.small(ui.t(v5_stats::UNREFERENCED_NOTE)));
                for (idx, (uid, utitle)) in sub.unappeared.iter().take(8).enumerate() {
                    let open = self.open.clone();
                    let click_id = uid.clone();
                    let label: SharedString = if utitle.trim().is_empty() {
                        ui.t(keys::k4_book::UNTITLED_ENTRY)
                    } else {
                        utitle.clone().into()
                    };
                    sec = sec.child(
                        div()
                            .id(ui.id(&format!("unapp-{idx}-{uid}")))
                            .rounded(px(radius::SM))
                            .px(px(4.0))
                            .py(px(1.5))
                            .hover(move |st| st.bg(p.wash_hover()))
                            .when_some(open, move |el, open| {
                                el.cursor_pointer().on_click(move |_, window, cx| {
                                    open(
                                        Scope::Entry {
                                            id: click_id.clone(),
                                            module: None,
                                        },
                                        window,
                                        cx,
                                    )
                                })
                            })
                            .child(
                                div()
                                    .font_role(Role::Ui)
                                    .type_px(ui.theme.scale.caption, ui.theme.scale.line_caption)
                                    .text_color(p.ink(2).solid())
                                    .child(label),
                            ),
                    );
                }
            }
            sections.push(sec.into_any_element());
        }

        // An entry with entries attached: what their prose mentions most.
        if !data.core.is_empty() {
            sections.push(
                div()
                    .debug_selector(|| "stats-core-entries".into())
                    .child(self.ref_list(ui, "core", ui.t(v5_stats::CORE_ENTRIES), &data.core))
                    .into_any_element(),
            );
        }
        // An entry with entries living under it: where those are mentioned.
        if let Some(dist) = &data.distribution {
            let mut sec = ui
                .section(Some(ui.t(v5_stats::MEMBERSHIP_DISTRIBUTION)))
                .debug_selector(|| "stats-membership-distribution".into());
            if !dist.hosts.is_empty() {
                sec = sec.children(self.ref_rows(ui, "dist", &dist.hosts));
            }
            if dist.unattached > 0 {
                sec = sec.child(
                    div()
                        .px(px(4.0))
                        .debug_selector(|| "stats-distribution-unattached".into())
                        .child(ui.row(
                            ui.t(keys::left_sidebar::groups::UNAFFILIATED),
                            ui.n(dist.unattached as i64),
                        )),
                );
            }
            sections.push(sec.into_any_element());
        }

        sections.push(self.ref_list(
            ui,
            "out",
            ui.t(v5_stats::OUTBOUND_LINKS),
            &data.outbound_links,
        ));
        sections.push(self.ref_list(ui, "in", ui.t(v5_stats::INBOUND_LINKS), &data.inbound_links));

        if let (Some((doc_id, doc_title)), Some(open_history)) =
            (data.history_doc.clone(), self.open_history.clone())
        {
            sections.push(
                div()
                    .pt(px(4.0))
                    .child(
                        Button::new(ui.id("history-btn"), ui.t(keys::entry_snapshot::OPEN))
                            .icon(Icon::Rotate)
                            .small()
                            .on_click(move |_, window, cx| {
                                open_history(doc_id.clone(), doc_title.clone(), window, cx)
                            }),
                    )
                    .into_any_element(),
            );
        }

        sections
    }

    fn render_recent(&self, ui: &Ui<'_>, data: &Loaded) -> AnyElement {
        use keys::right_sidebar::stats;
        let today = crate::model::today_words(&data.days, self.mine);
        let week = data.days.week - data.days.today + today;
        let streak = if today > 0 {
            data.days.streak_before + 1
        } else {
            0
        };
        let streak: SharedString = match streak {
            0 => ui.t(keys::project_picker::heat::NOT_YET_TODAY),
            n => format!("{n} {}", ui.t(keys::project_picker::heat::DAYS_UNIT)).into(),
        };
        let said = streak.clone();
        let mut recent = ui
            .section(Some(ui.t(stats::RECENT)))
            .child(ui.row(
                ui.t(keys::dashboard::today::WEEK),
                ui.words(week.max(0) as u64),
            ))
            .child(
                ui.row(
                    ui.t(keys::dashboard::today::STREAK),
                    div()
                        .debug_selector(move || format!("stats-streak-{said}"))
                        .child(streak),
                ),
            );

        const RAIL_RECENT_DAYS: usize = 7;
        let total_days = data.days.days.len();
        let tail_start = total_days.saturating_sub(RAIL_RECENT_DAYS);
        let tail = &data.days.days[tail_start..];
        let max_day = tail
            .iter()
            .enumerate()
            .map(|(i, d)| {
                if i + 1 == tail.len() {
                    today.max(0) as u64
                } else {
                    d.words.max(0) as u64
                }
            })
            .max()
            .unwrap_or(1)
            .max(1);
        for (i, day) in tail.iter().enumerate().rev() {
            let last = i + 1 == tail.len();
            let label = if last {
                ui.t(keys::project_picker::heat::TODAY).to_string()
            } else {
                day.day.clone()
            };
            let w = if last { today } else { day.words }.max(0) as u64;
            let frac = (w as f32 / max_day as f32).clamp(0.0, 1.0);
            recent = recent.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(ui.row(label, ui.words(w)))
                    .child(ui.stroke(&format!("day-{i}"), frac, None)),
            );
        }
        recent.into_any_element()
    }

    /// Universal Filled Stats Dashboard (Project overview OR active Entry deep dive).
    fn render_filled_dashboard(
        &self,
        ui: &Ui<'_>,
        data: &Rc<Loaded>,
        live: &Live,
        fill_width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use keys::{k4_pages, right_sidebar::stats, v5_fill, v5_stats};
        let p = ui.theme.palette;
        let s = ui.theme.scale;
        let two_col = fill_width >= 820.0;
        // A phone's page ends where its foot row begins.
        let (side, foot) = if ui.narrow {
            (16.0, 24.0)
        } else {
            (28.0, 40.0)
        };
        let page = |el: gpui::Stateful<gpui::Div>| {
            el.debug_selector(|| "stats-filled-root".into())
                .size_full()
                .child(dr_ui::touch::settles(self.id.clone()))
        };

        // Material scope in filled mode: centered paper slips.
        if matches!(data.scope, Scope::Material(_)) {
            return page(scroll_y(ElementId::Name(self.id.clone())))
                .child(
                    div()
                        .w_full()
                        .max_w(px(760.0))
                        .mx_auto()
                        .px(px(side))
                        .pt(px(if ui.narrow { side } else { 24.0 }))
                        .pb(px(foot))
                        .flex()
                        .flex_col()
                        .gap(px(16.0))
                        .child(paper::slip_card(
                            ui.id("dash-material-card"),
                            Some("dash-material-card"),
                            &ui.theme,
                            Some(data.title.clone().into()),
                            None,
                            self.render_material(ui, data),
                        )),
                )
                .into_any_element();
        }

        let worked = self.worked(data, live);
        let has_active_entry = matches!(data.scope, Scope::Entry { .. });
        let effective_scope = if has_active_entry {
            self.dashboard_scope
        } else {
            DashboardScope::Project
        };

        let header_title: SharedString = match effective_scope {
            DashboardScope::Project => data.project_title.clone().into(),
            DashboardScope::Current => {
                if data.title.trim().is_empty() {
                    ui.t(keys::k4_book::UNTITLED_ENTRY)
                } else {
                    data.title.clone().into()
                }
            }
        };
        let header_sub = match effective_scope {
            DashboardScope::Project => ui.t(v5_stats::PROJECT_OVERVIEW),
            DashboardScope::Current => ui.t(v5_stats::ENTRY_COORDINATES),
        };

        let scope_toggle = has_active_entry.then(|| {
            let view_entity = cx.entity().downgrade();
            Segmented::new(
                ui.id("dash-scope-switch"),
                [ui.t(v5_stats::SCOPE_PROJECT), ui.t(v5_stats::SCOPE_CURRENT)],
                effective_scope.index(),
            )
            .text_size(s.caption)
            .pad_x(10.0)
            .shorter(2.0)
            .on_change(move |idx, _, cx| {
                if let Some(v) = view_entity.upgrade() {
                    v.update(cx, |this, cx| {
                        this.set_dashboard_scope(DashboardScope::from_index(idx), cx);
                    });
                }
            })
        });

        let rail = ui.theme.density.rail();
        let header = div()
            .id(ui.id("dash-header"))
            .debug_selector(|| "stats-dash-header".into())
            .w_full()
            .pb(px(rail.pad_y))
            .border_b(px(surface::HAIRLINE))
            .border_color(p.hairline())
            .flex()
            // In a phone's column the name has the whole width, the switch
            // under it.
            .map(|el| {
                if ui.narrow {
                    el.flex_col().items_start()
                } else {
                    el.flex_row().items_end().justify_between()
                }
            })
            .gap(px(if ui.narrow { 10.0 } else { rail.section_gap }))
            .child(
                div()
                    .min_w_0()
                    .when(!ui.narrow, |el| el.flex_1())
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(ui.small(header_sub))
                    .child(
                        div()
                            .font_role(Role::Structure)
                            .weight(weight::BOLD)
                            .type_px(s.heading, s.heading * 1.35)
                            .text_color(p.ink(1).solid())
                            .when(!ui.narrow, |el| {
                                el.overflow_hidden().whitespace_nowrap().text_ellipsis()
                            })
                            .child(header_title),
                    ),
            )
            .children(scope_toggle);

        let pair_row = |left: AnyElement, right: AnyElement| -> AnyElement {
            if two_col {
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_stretch()
                    .gap(px(16.0))
                    .child(div().flex_1().min_w_0().child(left))
                    .child(div().flex_1().min_w_0().child(right))
                    .into_any_element()
            } else {
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    .child(left)
                    .child(right)
                    .into_any_element()
            }
        };

        let mut stack: Vec<AnyElement> = vec![header.into_any_element()];

        match effective_scope {
            DashboardScope::Project => {
                let proj_struct = self.live_project_structure(data, live);
                let total_words = proj_struct.words;
                let rt = analytics::estimate_reading_time(proj_struct.words, proj_struct.chars);

                // KPI Summary Strip
                let mut kpis: Vec<AnyElement> = Vec::new();
                let target_sub = data.word_target.filter(|&t| t > 0).map(|t| {
                    SharedString::from(format!("{} / {}", ui.n(total_words as i64), ui.n(t)))
                });
                let target_prog = crate::model::progress(total_words, data.word_target)
                    .map(|f| ("kpi-word-target".to_owned(), f));
                kpis.push(charts::kpi_tile(
                    ui.id("kpi-total-words"),
                    ui,
                    ui.t(keys::workspace_word_tally::BOOK),
                    ui.words(total_words),
                    target_sub,
                    target_prog,
                ));

                let shown_entries = if data.has_book {
                    data.entries
                } else {
                    data.total_entries
                };
                kpis.push(charts::kpi_tile(
                    ui.id("kpi-entries"),
                    ui,
                    ui.t(keys::k4_book::ENTRY_TOTAL),
                    ui.n(shown_entries as i64),
                    Some(
                        format!(
                            "{}: {}",
                            ui.t(v5_stats::TEMPLATES_TOTAL),
                            ui.n(data.template_count as i64)
                        )
                        .into(),
                    ),
                    None,
                ));

                kpis.push(charts::kpi_tile(
                    ui.id("kpi-reading-time"),
                    ui,
                    ui.t(v5_stats::READING_TIME),
                    charts::format_reading_time(ui, rt),
                    Some(
                        format!(
                            "{}: {}",
                            ui.t(v5_stats::PARAGRAPHS_COUNT),
                            ui.n(proj_struct.paragraphs as i64)
                        )
                        .into(),
                    ),
                    None,
                ));

                if data.has_book {
                    let writing_kpis = &worked.kpis;
                    let days_unit = ui.t(keys::project_picker::heat::DAYS_UNIT);

                    kpis.push(charts::kpi_tile(
                        ui.id("kpi-active-30"),
                        ui,
                        ui.t(v5_stats::ACTIVE_DAYS30),
                        format!("{} / 30", writing_kpis.active_days_30),
                        Some(
                            format!(
                                "{}: {}",
                                ui.t(keys::project_picker::heat::TODAY),
                                ui.words(writing_kpis.today_words)
                            )
                            .into(),
                        ),
                        None,
                    ));

                    kpis.push(charts::kpi_tile(
                        ui.id("kpi-longest-streak"),
                        ui,
                        ui.t(v5_stats::LONGEST_STREAK),
                        format!("{} {}", writing_kpis.longest_streak, days_unit),
                        (writing_kpis.current_streak > 0).then(|| {
                            format!(
                                "{}: {} {}",
                                ui.t(keys::dashboard::today::STREAK),
                                writing_kpis.current_streak,
                                days_unit
                            )
                            .into()
                        }),
                        None,
                    ));

                    let (best_val, best_sub) = match &writing_kpis.best_day {
                        Some((d, w)) => (ui.words(*w), Some(SharedString::from(d.clone()))),
                        None => (SharedString::from("—"), None),
                    };
                    kpis.push(charts::kpi_tile(
                        ui.id("kpi-best-day"),
                        ui,
                        ui.t(v5_stats::BEST_DAY),
                        best_val,
                        best_sub,
                        None,
                    ));

                    stack.push(
                        div()
                            .id(ui.id("dash-kpi-strip"))
                            .debug_selector(|| "stats-kpi-strip".into())
                            .w_full()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(12.0))
                            .children(kpis)
                            .into_any_element(),
                    );

                    // 365-Day Writing Activity Heatmap
                    stack.push(charts::render_activity_heatmap(
                        ui,
                        &worked.heatmap,
                        data.daily_word_target,
                        self.hovered_heatmap,
                        self.heatmap_bounds.clone(),
                        cx,
                    ));

                    // Daily Output + 7-day rolling avg + Daily Target | Cumulative Growth + Word Target + ETA
                    let trend_card = charts::render_daily_trend(
                        ui,
                        &worked.trend,
                        self.trend_range,
                        data.daily_word_target,
                        self.hovered_daily,
                        self.daily_bounds.clone(),
                        cx,
                    );
                    let cumulative_card = charts::render_cumulative_growth(
                        ui,
                        &worked.cumulative,
                        self.trend_range,
                        data.word_target,
                        self.hovered_cumulative,
                        self.cumulative_bounds.clone(),
                        cx,
                    );
                    stack.push(pair_row(trend_card, cumulative_card));

                    // Full-Width Interactive Length Rhythm
                    let bars = data.rhythm_bars();
                    if !bars.is_empty() {
                        stack.push(charts::render_length_rhythm(
                            ui,
                            bars,
                            &worked.words,
                            &data.group_rhythm,
                            self.hovered_rhythm,
                            None,
                            true,
                            self.open.clone(),
                            |raw| self.status_label(raw),
                            &self.rendered_rhythm_readout,
                            cx,
                        ));
                    }

                    // Document Length Distribution Histogram | Weekday Distribution (Mon–Sun)
                    stack.push(pair_row(
                        charts::render_length_histogram(ui, &worked.lengths, self.hovered_hist, cx),
                        charts::render_weekday_distribution(
                            ui,
                            &worked.weekdays,
                            self.hovered_weekday,
                            cx,
                        ),
                    ));

                    let struct_card = charts::render_structure_reading(
                        ui,
                        "project",
                        "dash-structure-project",
                        proj_struct,
                        &data.template_breakdown,
                    );
                    let mut right_children: Vec<AnyElement> = Vec::new();
                    if let Some(comp_el) = self.completion_bar(ui, data) {
                        right_children.push(
                            div()
                                .pb(px(10.0))
                                .border_b(px(surface::HAIRLINE))
                                .border_color(p.hairline())
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .child(ui.small(ui.t(stats::COMPLETION)))
                                .child(comp_el)
                                .into_any_element(),
                        );
                    }
                    right_children.push(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(ui.small(ui.t(stats::REFERENCES)))
                            .children(self.ref_rows(ui, "dash-proj-ref", &data.project_top_links))
                            .into_any_element(),
                    );
                    let refs_card = paper::slip_card(
                        ui.id("dash-completion-refs"),
                        Some("dash-completion-refs"),
                        &ui.theme,
                        Some(ui.t(stats::REFERENCES)),
                        None,
                        right_children,
                    )
                    .into_any_element();
                    stack.push(pair_row(struct_card, refs_card));
                } else {
                    // Bookless / flat Markdown vault filled dashboard.
                    let h_total = proj_struct.headings.total();
                    let h_sub = format!(
                        "{} {} · {} {} · {} {}",
                        ui.t(k4_pages::H1),
                        proj_struct.headings.h1,
                        ui.t(k4_pages::H2),
                        proj_struct.headings.h2,
                        ui.t(k4_pages::H3),
                        proj_struct.headings.h3,
                    );
                    kpis.push(charts::kpi_tile(
                        ui.id("kpi-headings"),
                        ui,
                        ui.t(v5_stats::HEADINGS_COUNT),
                        ui.n(h_total as i64),
                        Some(h_sub.into()),
                        None,
                    ));

                    stack.push(
                        div()
                            .id(ui.id("dash-kpi-strip"))
                            .debug_selector(|| "stats-kpi-strip".into())
                            .w_full()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(12.0))
                            .children(kpis)
                            .into_any_element(),
                    );

                    let bars = data.rhythm_bars();
                    if !bars.is_empty() {
                        stack.push(charts::render_length_rhythm(
                            ui,
                            bars,
                            &worked.words,
                            &[],
                            self.hovered_rhythm,
                            None,
                            true,
                            self.open.clone(),
                            |raw| self.status_label(raw),
                            &self.rendered_rhythm_readout,
                            cx,
                        ));
                    }

                    let hist_card =
                        charts::render_length_histogram(ui, &worked.lengths, self.hovered_hist, cx);
                    let struct_card = charts::render_structure_reading(
                        ui,
                        "vault",
                        "dash-structure-vault",
                        proj_struct,
                        &data.template_breakdown,
                    );
                    stack.push(pair_row(hist_card, struct_card));

                    if !data.project_top_links.is_empty() {
                        stack.push(
                            paper::slip_card(
                                ui.id("dash-vault-refs"),
                                Some("dash-vault-refs"),
                                &ui.theme,
                                Some(ui.t(stats::REFERENCES)),
                                None,
                                self.ref_rows(ui, "dash-vault-ref", &data.project_top_links),
                            )
                            .into_any_element(),
                        );
                    }
                }
            }
            DashboardScope::Current => {
                let entry_id = match &data.scope {
                    Scope::Entry { id, .. } => Some(id.as_str()),
                    _ => None,
                };
                let entry_struct = self.live_entry_structure(data, live);
                let proj_struct = self.live_project_structure(data, live);
                let rt = analytics::estimate_reading_time(entry_struct.words, entry_struct.chars);

                let share_sub = (proj_struct.words > 0).then(|| {
                    let pct = (entry_struct.words as f64 / proj_struct.words as f64) * 100.0;
                    ui.fmt(
                        v5_stats::SHARE_OF_TOTAL,
                        &[("pct", &analytics::format_share_pct(pct))],
                    )
                });
                let h_sub = format!(
                    "{} {} · {} {} · {} {}",
                    ui.t(k4_pages::H1),
                    entry_struct.headings.h1,
                    ui.t(k4_pages::H2),
                    entry_struct.headings.h2,
                    ui.t(k4_pages::H3),
                    entry_struct.headings.h3,
                );

                let entry_kpis = div()
                    .id(ui.id("dash-entry-kpis"))
                    .debug_selector(|| "stats-entry-kpis".into())
                    .w_full()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(12.0))
                    .child(charts::kpi_tile(
                        ui.id("kpi-entry-words"),
                        ui,
                        ui.t(keys::k4_book::ENTRY_WORDS),
                        ui.words(entry_struct.words),
                        share_sub,
                        None,
                    ))
                    .child(charts::kpi_tile(
                        ui.id("kpi-entry-paragraphs"),
                        ui,
                        ui.t(v5_stats::PARAGRAPHS_COUNT),
                        ui.n(entry_struct.paragraphs as i64),
                        (entry_struct.paragraphs > 0).then(|| {
                            format!(
                                "{}: {}",
                                ui.t(v5_stats::AVG_PARAGRAPH),
                                ui.words(entry_struct.avg_paragraph_words())
                            )
                            .into()
                        }),
                        None,
                    ))
                    .child(charts::kpi_tile(
                        ui.id("kpi-entry-headings"),
                        ui,
                        ui.t(v5_stats::HEADINGS_COUNT),
                        ui.n(entry_struct.headings.total() as i64),
                        Some(h_sub.into()),
                        None,
                    ))
                    .child(charts::kpi_tile(
                        ui.id("kpi-entry-reading"),
                        ui,
                        ui.t(v5_stats::READING_TIME),
                        charts::format_reading_time(ui, rt),
                        None,
                        None,
                    ));
                stack.push(entry_kpis.into_any_element());

                let mut coord_children: Vec<AnyElement> = Vec::new();
                if let Some(coords) = &data.coordinates {
                    if let Some(tpl) = &coords.template_name {
                        coord_children
                            .push(ui.row(ui.t(stats::NAME), tpl.clone()).into_any_element());
                    }
                    if let Some(parent) = &coords.parent_title {
                        coord_children.push(
                            ui.row(ui.t(v5_fill::LIVES_IN), parent.clone())
                                .into_any_element(),
                        );
                    }
                    if let Some(st) = &coords.status {
                        coord_children.push(
                            ui.row(ui.t(stats::COMPLETION), self.status_label(st))
                                .into_any_element(),
                        );
                    }
                    if let Some(pos) = coords.book_position {
                        coord_children.push(
                            ui.row(ui.t(v5_stats::PROJECT_OVERVIEW), format!("#{pos}"))
                                .into_any_element(),
                        );
                    }
                    if let Some(ts) = coords.updated_at {
                        coord_children.push(
                            ui.row(ui.t(stats::UPDATED), Self::format_unix_date(ts))
                                .into_any_element(),
                        );
                    }
                }
                if let Some(sub) = &data.subtree {
                    coord_children.push(
                        div()
                            .pt(px(8.0))
                            .border_t(px(surface::HAIRLINE))
                            .border_color(p.hairline())
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(ui.small(ui.t(v5_stats::CHILDREN_AGGREGATE)))
                            .child(ui.row(
                                ui.t(keys::k4_book::ENTRY_TOTAL),
                                ui.n(sub.child_count as i64),
                            ))
                            .child(
                                ui.row(ui.t(keys::k4_book::ENTRY_WORDS), ui.words(sub.total_words)),
                            )
                            .child(ui.row(
                                ui.t(stats::REFERENCES),
                                format!("{} / {}", sub.appeared_count, sub.child_count),
                            ))
                            .into_any_element(),
                    );
                }
                if let (Some((doc_id, doc_title)), Some(open_history)) =
                    (data.history_doc.clone(), self.open_history.clone())
                {
                    coord_children.push(
                        div()
                            .pt(px(6.0))
                            .child(
                                Button::new(
                                    ui.id("dash-history-btn"),
                                    ui.t(keys::entry_snapshot::OPEN),
                                )
                                .icon(Icon::Rotate)
                                .small()
                                .on_click(move |_, window, cx| {
                                    open_history(doc_id.clone(), doc_title.clone(), window, cx)
                                }),
                            )
                            .into_any_element(),
                    );
                }

                let coords_card = paper::slip_card(
                    ui.id("dash-entry-coords"),
                    Some("dash-entry-coords"),
                    &ui.theme,
                    Some(ui.t(v5_stats::ENTRY_COORDINATES)),
                    None,
                    coord_children,
                )
                .into_any_element();

                let refs_card = paper::slip_card(
                    ui.id("dash-entry-refs"),
                    Some("dash-entry-refs"),
                    &ui.theme,
                    Some(ui.t(stats::REFERENCES)),
                    None,
                    vec![
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(ui.small(ui.t(v5_stats::OUTBOUND_LINKS)))
                            .children(self.ref_rows(ui, "dash-cur-out", &data.outbound_links))
                            .into_any_element(),
                        div()
                            .pt(px(8.0))
                            .border_t(px(surface::HAIRLINE))
                            .border_color(p.hairline())
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(ui.small(ui.t(v5_stats::INBOUND_LINKS)))
                            .children(self.ref_rows(ui, "dash-cur-in", &data.inbound_links))
                            .into_any_element(),
                    ],
                )
                .into_any_element();

                stack.push(pair_row(coords_card, refs_card));
                stack.push(charts::render_structure_reading(
                    ui,
                    "entry",
                    "dash-structure-entry",
                    entry_struct,
                    &[],
                ));

                let bars = data.rhythm_bars();
                if !bars.is_empty() {
                    stack.push(charts::render_length_rhythm(
                        ui,
                        bars,
                        &worked.words,
                        &[],
                        self.hovered_rhythm,
                        entry_id,
                        true,
                        self.open.clone(),
                        |raw| self.status_label(raw),
                        &self.rendered_rhythm_readout,
                        cx,
                    ));
                }
            }
        }

        page(scroll_y(ElementId::Name(self.id.clone())))
            .child(
                div()
                    .w_full()
                    .max_w(px(1080.0))
                    .mx_auto()
                    .px(px(side))
                    .pt(px(if ui.narrow { side } else { 20.0 }))
                    .pb(px(foot))
                    .flex()
                    .flex_col()
                    .gap(px(if ui.narrow { 16.0 } else { 20.0 }))
                    .children(stack),
            )
            .into_any_element()
    }
}

impl Render for View {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A material has nothing to chart.
        if !dr_ui::touch::is_phone(cx) || matches!(self.scope, Scope::Material(_)) {
            return self.numbers(false, window, cx);
        }
        let theme = Theme::of(window, cx);
        let (charts, tabs) = (self.charts_tab, self.phone_tabs(&theme, cx));
        let which = if charts { TAB_CHARTS } else { TAB_OVERVIEW };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(tabs)
            .child(
                // Each scrolls for itself.
                div()
                    .id(ElementId::Name(format!("{}-{which}", self.id).into()))
                    .flex_1()
                    .min_h_0()
                    .child(self.numbers(charts, window, cx)),
            )
            .into_any_element()
    }
}

impl View {
    /// The panel under its Tabs: the charts when a phone's Tab is theirs or
    /// a computer's panel is wide enough, else the rail's rows.
    fn numbers(&mut self, charts: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        use keys::{right_sidebar::stats, v5_stats};
        let theme = Theme::of(window, cx);
        let r = theme.density.rail();
        let ui = Ui {
            theme,
            i18n: &self.i18n,
            id: self.id.clone(),
            narrow: theme.touch() && self.fill_width.is_none_or(|w| w < WIDE),
        };
        let live = LiveWords::read(cx).clone();
        let data = self.loaded.clone();

        // The filled dashboard.
        let wide = !dr_ui::touch::is_phone(cx) && self.fill_width.is_some_and(|w| w >= WIDE);
        if charts || wide {
            if let Some(data) = data.as_ref() {
                let width = self.fill_width.unwrap_or_default();
                return self.render_filled_dashboard(&ui, data, &live, width, cx);
            }
            if charts {
                // Not the overview meanwhile: its Tab is not on.
                return div().size_full().into_any_element();
            }
        }

        // Material scope (rail): real file & usage statistics.
        if let Some(data) = data.as_ref()
            && matches!(data.scope, Scope::Material(_))
        {
            return scroll_y(ElementId::Name(self.id.clone()))
                .size_full()
                .px(px(r.pad_x))
                .pt(px(r.pad_y))
                .pb(px(r.pad_y + 14.0))
                .flex()
                .flex_col()
                .gap(px(r.section_gap))
                .child(dr_ui::touch::settles(self.id.clone()))
                .children(self.render_material(&ui, data))
                .into_any_element();
        }

        // Bookless project (rail): Project Overview + interactive rhythm + Entry/Link stats.
        if let Some(data) = data.as_ref()
            && !data.has_book
        {
            let mut body = scroll_y(ElementId::Name(self.id.clone()))
                .size_full()
                .px(px(r.pad_x))
                .pt(px(r.pad_y))
                .pb(px(r.pad_y + 14.0))
                .flex()
                .flex_col()
                .gap(px(r.section_gap))
                .child(dr_ui::touch::settles(self.id.clone()))
                .child(
                    ui.section(Some(ui.t(v5_stats::PROJECT_OVERVIEW)))
                        .child(ui.row(
                            ui.t(keys::k4_book::ENTRY_TOTAL),
                            ui.n(data.total_entries as i64),
                        ))
                        .child(ui.row(
                            ui.t(v5_stats::TEMPLATES_TOTAL),
                            ui.n(data.template_count as i64),
                        )),
                );
            if matches!(data.scope, Scope::Entry { .. }) {
                if let Some(es) = data.entry_structure {
                    body = body.child(self.render_rail_entry_structure(&ui, es, data.shape));
                }
                body = body.children(self.render_entry_extras(&ui, data));
            } else {
                let bars = data.rhythm_bars();
                if !bars.is_empty() {
                    body = body.child(charts::render_length_rhythm(
                        &ui,
                        bars,
                        &Self::bar_words(bars, &live),
                        &[],
                        self.hovered_rhythm,
                        None,
                        false,
                        self.open.clone(),
                        |raw| self.status_label(raw),
                        &self.rendered_rhythm_readout,
                        cx,
                    ));
                }
                if !data.inbound_links.is_empty() {
                    body = body.child(self.ref_list(
                        &ui,
                        "top-refs",
                        ui.t(stats::REFERENCES),
                        &data.inbound_links,
                    ));
                }
            }
            return body.into_any_element();
        }

        // Compact rail mode for projects with book prose.
        let words = |n: Option<u64>| {
            n.map_or_else(
                || ui.t(keys::workspace_word_tally::COUNTING),
                |n| ui.words(n),
            )
        };
        let label = match (live.selection, &self.scope) {
            (Some(_), _) => keys::workspace_word_tally::SELECTION,
            (_, Scope::Book) => keys::workspace_word_tally::BOOK,
            (_, Scope::Entry { .. }) => keys::k4_book::ENTRY_WORDS,
            (_, Scope::Material(_)) => keys::k4_book::MATERIAL_WORDS,
        };
        let mut first = ui.section(None).child(ui.small(ui.t(label))).child(
            div()
                .font_role(Role::Structure)
                .weight(weight::BOLD)
                .tabular_nums()
                .type_px(theme.scale.heading, theme.scale.heading * 1.3)
                .text_color(theme.palette.ink(1).solid())
                .child(words(live.selection.or_else(|| {
                    data.as_ref().and_then(|d| d.words(&live)).map(|n| n.words)
                }))),
        );
        if self.scope != Scope::Book || live.selection.is_some() {
            first = first.child(
                ui.row(
                    ui.t(keys::workspace_word_tally::BOOK),
                    words(
                        data.as_ref()
                            .and_then(|d| d.book_words(&live))
                            .map(|n| n.words),
                    ),
                ),
            );
        }

        let mut progress = ui.section(Some(ui.t(stats::WRITING_PROGRESS)));
        if let Some(data) = data.as_ref() {
            let today = crate::model::today_words(&data.days, self.mine);
            first = first.child(ui.row(
                ui.t(keys::project_picker::heat::TODAY),
                ui.words(today.max(0) as u64),
            ));
            if let Some(f) =
                crate::model::progress(today.max(0) as u64, data.days.daily_word_target)
            {
                first = first.child(ui.stroke("today", f, None));
            }
            progress =
                progress.child(ui.row(ui.t(keys::k4_book::ENTRY_TOTAL), data.entries.to_string()));
            if let Some(bw) = data.book_words(&live) {
                if data.entries > 0 {
                    progress = progress.child(ui.row(
                        ui.t(v5_stats::MEAN_WORDS),
                        ui.words(bw.words / data.entries as u64),
                    ));
                }
                if let Some(target) = data.word_target.filter(|&t| t > 0) {
                    progress = progress.child(ui.row(
                        ui.t(stats::WRITTEN_TARGET),
                        format!("{} / {}", ui.n(bw.words as i64), ui.n(target)),
                    ));
                }
                if let Some(f) = crate::model::progress(bw.words, data.word_target) {
                    progress = progress.child(ui.stroke("book", f, None));
                }
            }
        }

        let mut sections: Vec<AnyElement> = vec![first.into_any_element()];

        if let Some(data) = data.as_ref() {
            if matches!(data.scope, Scope::Entry { .. }) {
                let entry_struct = self.live_entry_structure(data, &live);
                sections.push(self.render_rail_entry_structure(&ui, entry_struct, data.shape));
            }

            let mut modules = ui.section(None);
            for doc in &data.documents {
                let name = if doc.retained {
                    ui.t(keys::k4_book::RETAINED_CONTENT).to_string()
                } else {
                    doc.name.clone()
                };
                let name = if matches!(data.scope, Scope::Book) {
                    format!(
                        "{} · {}",
                        doc.entry_title.as_deref().unwrap_or_default(),
                        name
                    )
                } else {
                    name
                };
                let mut row = div()
                    .id(ElementId::Name(format!("{}-{}", self.id, doc.id).into()))
                    .child(
                        ui.row(
                            name,
                            words(
                                live.docs
                                    .get(&doc.id)
                                    .copied()
                                    .or(doc.metrics)
                                    .map(|n| n.words),
                            ),
                        ),
                    );
                if let (Some(open), Some(entry)) = (self.open.clone(), doc.entry.clone()) {
                    let module = doc.module.clone();
                    row = row.cursor_pointer().on_click(move |_, window, cx| {
                        open(
                            Scope::Entry {
                                id: entry.clone(),
                                module: module.clone(),
                            },
                            window,
                            cx,
                        )
                    });
                }
                modules = modules.child(row);
            }
            if !data.documents.is_empty() {
                sections.push(modules.into_any_element());
            }
        }

        sections.push(progress.into_any_element());

        if let Some(data) = data.as_ref() {
            if matches!(data.scope, Scope::Book) {
                sections.extend(self.render_rail_book_charts(&ui, data, &live, cx));
            } else if matches!(data.scope, Scope::Entry { .. }) {
                sections.extend(self.render_entry_extras(&ui, data));
            }
            sections.push(self.render_recent(&ui, data));
            if matches!(data.scope, Scope::Book) && !data.inbound_links.is_empty() {
                sections.push(self.ref_list(
                    &ui,
                    "book-refs",
                    ui.t(stats::REFERENCES),
                    &data.inbound_links,
                ));
            }
        }

        scroll_y(ElementId::Name(self.id.clone()))
            .size_full()
            .px(px(r.pad_x))
            .pt(px(r.pad_y))
            .pb(px(r.pad_y + 14.0))
            .flex()
            .flex_col()
            .gap(px(r.section_gap))
            .child(dr_ui::touch::settles(self.id.clone()))
            .children(sections)
            .into_any_element()
    }
}

/// Wires the host callback that opens M09 snapshot history from the Stats tab.
pub fn set_open_history(id: &str, open_history: Option<OpenHistory>, cx: &mut App) {
    if let Some(v) = view(id, cx) {
        v.update(cx, |v, _| v.set_open_history(open_history));
    }
}

/// Switches the Stats tab into multi-column dashboard layout when filled.
pub fn set_fill_width(id: &str, width: Option<f32>, cx: &mut App) {
    if let Some(v) = view(id, cx) {
        v.update(cx, |v, cx| v.set_fill_width(width, cx));
    }
}

fn ensure_view(id: &str, book: &str, cx: &mut App) -> Option<(Entity<View>, Option<i64>)> {
    let key: SharedString = id.to_owned().into();
    let hub = cx.try_global::<crate::Hub>()?;
    let lib = hub.lib.clone();
    let existing = hub.v3_views.get(&key).cloned();
    let mine = hub.recorder.as_ref().and_then(|r| r.today(book));
    if existing.as_ref().is_none_or(|v| v.read(cx).book != book)
        && let Some(r) = hub.recorder.as_ref()
    {
        r.track(book);
    }
    let view = existing.unwrap_or_else(|| {
        let v = cx.new(|_| View::new(key.clone(), lib));
        let weak = v.downgrade();
        cx.observe_global::<LiveWords>(move |cx| {
            if let Some(v) = weak.upgrade() {
                v.update(cx, |_, cx| cx.notify());
            }
        })
        .detach();
        cx.global_mut::<crate::Hub>()
            .v3_views
            .insert(key, v.clone());
        v
    });
    Some((view, mine))
}

/// Keeps the stats view hydrated in the background for `(book, scope)` so
/// opening the Stats tab renders immediately without a loading flash. For a
/// pane that does not show the tab, on every draw of the window: the numbers
/// are those of the last read, and showing the tab reads them again.
pub fn warm(id: &str, book: &str, scope: Scope, locale: Locale, platform: Platform, cx: &mut App) {
    if book.is_empty() {
        return;
    }
    let Some((view, mine)) = ensure_view(id, book, cx) else {
        return;
    };
    view.update(cx, |v, cx| {
        v.keep_warm(book, scope, locale, platform, cx);
        v.set_mine(mine, cx);
    });
}

/// Version-specific host API; the caller passes the actual entry/module
/// before any legacy nav_target conversion and maps Open directly to Target.
pub fn panel(
    id: &str,
    book: &str,
    scope: Scope,
    locale: Locale,
    platform: Platform,
    open: Option<Open>,
    cx: &mut App,
) -> gpui::AnyElement {
    let Some((view, mine)) = ensure_view(id, book, cx) else {
        return gpui::Empty.into_any_element();
    };
    view.update(cx, |v, cx| {
        v.show(book, scope, locale, platform, open, cx);
        v.set_mine(mine, cx);
    });
    view.into_any_element()
}

pub fn view(id: &str, cx: &App) -> Option<Entity<View>> {
    cx.try_global::<crate::Hub>()
        .and_then(|h| h.v3_views.get(&SharedString::from(id.to_owned())).cloned())
}
