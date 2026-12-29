//! Full-pane `UsageView`: live provider quotas, credit balances, saved reset credits,
//! contribution-style activity heatmap, token mix breakdown, and local SQLite
//! spend/token rollups with reference API-equivalent estimates. Zero idle timers —
//! updates happen only on explicit user actions (period switch, refresh, redeem) or
//! daemon replies.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use chrono::{Datelike, Duration, NaiveDate};
use gpui::prelude::*;
use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, KeyDownEvent, Render, ScrollHandle, Window,
    div, point, px,
};
use pled_harness_app::commands::reset_usage::duration_text;
use pled_harness_i18n::t;
use pled_harness_types::{
    DailyUsagePoint, ModelUsageRow, ProjectUsageRow, ProviderBalanceInfo, ProviderUsageRow,
    ResetCredits, UsageOverview, UsagePeriod, UsageRollup,
};

use crate::theme::ActiveTheme as _;
use crate::widgets::Scrollbar;

use super::settings_remote_logic::ago;
use super::usage_render::{
    render_daily_section, render_empty_state, render_error_banner, render_header,
    render_heatmap_section, render_models_section, render_projects_section, render_provider_table,
    render_providers_section, render_summary_cards, render_token_mix_bar,
};

/// Key context pushed on the root of [`UsageView`].
pub const USAGE_VIEW_KEY_CONTEXT: &str = "UsageView";
/// Maximum daily points displayed in the trend chart (most recent window).
pub const MAX_DAILY_POINTS: usize = 90;
/// Maximum model breakdown rows displayed.
pub const MAX_MODEL_ROWS: usize = 100;
/// Maximum project breakdown rows displayed.
pub const MAX_PROJECT_ROWS: usize = 100;

/// Ordered periods shown in the switcher.
pub const USAGE_PERIODS: [UsagePeriod; 4] = [
    UsagePeriod::Today,
    UsagePeriod::Days7,
    UsagePeriod::Days30,
    UsagePeriod::AllTime,
];

/// Metric plotted in the Daily Trend bar chart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrendMetric {
    Tokens,
    Cost,
}

/// Visual tone for a cost cell (never yellow for unpriced).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CostStyle {
    Billed,
    EstimatedApi,
    Unpriced,
    Empty,
}

/// Non-overlapping token composition summing to [`total_tokens`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TokenMix {
    pub uncached_input: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub output: u64,
    pub reasoning: u64,
    pub total: u64,
}

/// One calendar square in the contribution activity heatmap.
#[derive(Clone, Debug, PartialEq)]
pub struct HeatmapCell {
    pub date: NaiveDate,
    pub day: String,
    pub in_future: bool,
    pub level: u8,
    pub totals: UsageRollup,
}

/// One Monday..Sunday column of the activity heatmap.
#[derive(Clone, Debug, PartialEq)]
pub struct HeatmapWeek {
    pub month_label: Option<&'static str>,
    pub days: [HeatmapCell; 7],
}

/// Summary statistics shown alongside the activity heatmap.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HeatmapStats {
    pub current_streak: u32,
    pub longest_streak: u32,
    pub active_days: u32,
    pub window_days: u32,
    pub peak_day: Option<(String, u64)>,
    pub daily_avg_tokens: u64,
    pub total_tokens: u64,
    pub window_tokens: u64,
}

/// Built contribution grid ready for rendering.
#[derive(Clone, Debug, PartialEq)]
pub struct HeatmapGrid {
    pub weeks: Vec<HeatmapWeek>,
    pub stats: HeatmapStats,
}

/// Events emitted by [`UsageView`] for the shell host to dispatch to the daemon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UsageViewEvent {
    Close,
    SelectPeriod(UsagePeriod),
    Refresh {
        period: UsagePeriod,
        refresh_quotas: bool,
    },
    RedeemResetCredit {
        provider: String,
    },
}

/// Full-pane usage, quota, balance, and spend overview view.
pub struct UsageView {
    pub(super) overview: Option<UsageOverview>,
    pub(super) period: UsagePeriod,
    pub(super) trend_metric: Option<TrendMetric>,
    pub(super) loading: bool,
    pub(super) refreshing_quotas: bool,
    pub(super) error: Option<String>,
    pub(super) armed_redeem_provider: Option<String>,
    pub(super) redeeming_provider: Option<String>,
    scroll_handle: ScrollHandle,
    focus_handle: FocusHandle,
}

impl EventEmitter<UsageViewEvent> for UsageView {}

impl Focusable for UsageView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl UsageView {
    /// Creates an empty [`UsageView`] initialized to `initial_period` in the loading state.
    pub fn new(initial_period: UsagePeriod, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            overview: None,
            period: initial_period,
            trend_metric: None,
            loading: true,
            refreshing_quotas: false,
            error: None,
            armed_redeem_provider: None,
            redeeming_provider: None,
            scroll_handle: ScrollHandle::new(),
            focus_handle: cx.focus_handle(),
        }
    }

    /// Creates a [`UsageView`] pre-populated with `overview`.
    pub fn with_overview(
        overview: UsageOverview,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let period = overview.period;
        Self {
            overview: Some(overview),
            period,
            trend_metric: None,
            loading: false,
            refreshing_quotas: false,
            error: None,
            armed_redeem_provider: None,
            redeeming_provider: None,
            scroll_handle: ScrollHandle::new(),
            focus_handle: cx.focus_handle(),
        }
    }

    /// Replaces the displayed overview snapshot, clearing loading and error flags.
    pub fn set_overview(&mut self, overview: UsageOverview, cx: &mut Context<Self>) {
        self.set_overview_preserving_quotas(overview, false, false, cx);
    }

    /// Replaces the displayed overview snapshot, optionally preserving live quota/balance
    /// fields from the previous snapshot and keeping the non-blocking quota refresh flag set.
    pub fn set_overview_preserving_quotas(
        &mut self,
        mut overview: UsageOverview,
        preserve_live: bool,
        keep_refreshing: bool,
        cx: &mut Context<Self>,
    ) {
        if preserve_live && let Some(prev) = &self.overview {
            for row in &mut overview.providers {
                if let Some(prev_row) = prev.providers.iter().find(|p| p.provider == row.provider) {
                    if row.rate_windows.is_empty() && !prev_row.rate_windows.is_empty() {
                        row.rate_windows.clone_from(&prev_row.rate_windows);
                    }
                    if row.balance.is_none() {
                        row.balance.clone_from(&prev_row.balance);
                    }
                    if row.reset_credits.is_none() {
                        row.reset_credits.clone_from(&prev_row.reset_credits);
                    }
                    if row.quota_error.is_none() {
                        row.quota_error.clone_from(&prev_row.quota_error);
                    }
                }
            }
        }
        self.period = overview.period;
        if let Some(armed) = self.armed_redeem_provider.as_deref() {
            let still_available = overview
                .providers
                .iter()
                .find(|row| row.provider == armed)
                .and_then(|row| row.reset_credits.as_ref())
                .is_some_and(|credits| credits.supported && credits.available > 0);
            if !still_available {
                self.armed_redeem_provider = None;
            }
        }
        self.overview = Some(overview);
        self.loading = false;
        self.refreshing_quotas = keep_refreshing;
        self.error = None;
        self.redeeming_provider = None;
        cx.notify();
    }

    /// Updates the non-blocking live-quota refresh indicator state.
    pub fn set_refreshing_quotas(&mut self, refreshing: bool, cx: &mut Context<Self>) {
        if self.refreshing_quotas != refreshing {
            self.refreshing_quotas = refreshing;
            cx.notify();
        }
    }

    /// Updates loading indicator state.
    pub fn set_loading(&mut self, loading: bool, cx: &mut Context<Self>) {
        if self.loading != loading {
            self.loading = loading;
            cx.notify();
        }
    }

    /// Switches the daily trend bar chart metric (`Tokens` / `Cost`).
    pub fn set_trend_metric(&mut self, metric: TrendMetric, cx: &mut Context<Self>) {
        if self.trend_metric != Some(metric) {
            self.trend_metric = Some(metric);
            cx.notify();
        }
    }

    /// Displays or clears a top-level fetch error while preserving any previous snapshot.
    pub fn set_error(&mut self, error: Option<String>, cx: &mut Context<Self>) {
        self.loading = false;
        self.refreshing_quotas = false;
        self.redeeming_provider = None;
        self.error = error;
        cx.notify();
    }

    /// Marks which provider currently has a redeem request in flight.
    pub fn set_redeeming(&mut self, provider: Option<String>, cx: &mut Context<Self>) {
        self.redeeming_provider = provider;
        cx.notify();
    }

    /// Updates a provider's reset credits in place after `Reply::ResetCredits` or `ResetRedeemed`.
    pub fn apply_reset_credits(&mut self, credits: ResetCredits, cx: &mut Context<Self>) {
        if self.redeeming_provider.as_deref() == Some(credits.provider.as_str()) {
            self.redeeming_provider = None;
        }
        if credits.available == 0
            && self.armed_redeem_provider.as_deref() == Some(credits.provider.as_str())
        {
            self.armed_redeem_provider = None;
        }
        if let Some(overview) = &mut self.overview
            && let Some(row) = overview
                .providers
                .iter_mut()
                .find(|row| row.provider == credits.provider)
        {
            row.reset_credits = Some(credits);
        }
        cx.notify();
    }

    pub fn period(&self) -> UsagePeriod {
        self.period
    }

    pub fn overview(&self) -> Option<&UsageOverview> {
        self.overview.as_ref()
    }

    pub fn is_loading(&self) -> bool {
        self.loading
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn armed_redeem_provider(&self) -> Option<&str> {
        self.armed_redeem_provider.as_deref()
    }

    /// Switches the active period and asks the host to fetch updated rollups.
    pub fn select_period(&mut self, period: UsagePeriod, cx: &mut Context<Self>) {
        if self.period == period && self.overview.is_some() && !self.loading {
            return;
        }
        self.period = period;
        self.loading = true;
        self.error = None;
        self.scroll_handle.set_offset(point(px(0.0), px(0.0)));
        cx.emit(UsageViewEvent::SelectPeriod(period));
        cx.notify();
    }

    /// Triggers an explicit refresh including live provider quotas and balances.
    pub fn request_refresh(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        self.error = None;
        cx.emit(UsageViewEvent::Refresh {
            period: self.period,
            refresh_quotas: true,
        });
        cx.notify();
    }

    /// Two-step redeem: first click arms confirmation, second emits `RedeemResetCredit`.
    pub fn press_redeem(&mut self, provider: &str, cx: &mut Context<Self>) {
        if self.redeeming_provider.is_some() {
            return;
        }
        if self.armed_redeem_provider.as_deref() == Some(provider) {
            self.armed_redeem_provider = None;
            self.redeeming_provider = Some(provider.to_owned());
            cx.emit(UsageViewEvent::RedeemResetCredit {
                provider: provider.to_owned(),
            });
        } else {
            self.armed_redeem_provider = Some(provider.to_owned());
        }
        cx.notify();
    }

    /// Disarms any pending reset-credit confirmation.
    pub fn cancel_redeem(&mut self, cx: &mut Context<Self>) {
        if self.armed_redeem_provider.take().is_some() {
            cx.notify();
        }
    }

    fn handle_key_down(&mut self, ev: &KeyDownEvent, _w: &mut Window, cx: &mut Context<Self>) {
        if ev.keystroke.key.as_str() == "escape" && !ev.keystroke.modifiers.modified() {
            if self.armed_redeem_provider.take().is_some() {
                cx.notify();
            } else {
                cx.emit(UsageViewEvent::Close);
            }
            cx.stop_propagation();
        }
    }
}

impl Render for UsageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let id = cx.entity_id();
        let win_w = f32::from(crate::frame::size(window, cx).width);
        let wide = win_w >= 760.0;
        let heatmap_weeks = if win_w >= 960.0 {
            52
        } else if win_w >= 700.0 {
            36
        } else {
            22
        };
        let now_unix = chrono::Utc::now().timestamp();
        let today = chrono::Local::now().date_naive();
        let header = render_header(self, now_unix, &theme, cx);
        let mut sections = Vec::new();
        if let Some(error) = &self.error {
            sections.push(render_error_banner(error, &theme));
        }
        match &self.overview {
            Some(overview) => {
                sections.push(render_summary_cards(&overview.totals, &theme));
                if total_tokens(&overview.totals) > 0 {
                    sections.push(render_token_mix_bar(&overview.totals, &theme));
                }
                let hm_source = if !overview.heatmap_daily.is_empty() {
                    overview.heatmap_daily.as_slice()
                } else {
                    overview.daily.as_slice()
                };
                if !hm_source.is_empty() {
                    let grid = build_heatmap_grid(hm_source, today, heatmap_weeks);
                    sections.push(render_heatmap_section(&grid, &theme));
                }
                sections.push(render_providers_section(
                    self, overview, now_unix, &theme, cx,
                ));
                if !overview.daily.is_empty() {
                    let active_metric = self
                        .trend_metric
                        .unwrap_or_else(|| default_trend_metric(&overview.daily));
                    sections.push(render_daily_section(
                        self,
                        &overview.daily,
                        active_metric,
                        &theme,
                        cx,
                    ));
                }
                if !overview.providers.is_empty() {
                    sections.push(render_provider_table(
                        &overview.providers,
                        &overview.totals,
                        wide,
                        &theme,
                    ));
                }
                if !overview.models.is_empty() {
                    sections.push(render_models_section(
                        &overview.models,
                        &overview.totals,
                        wide,
                        &theme,
                    ));
                }
                if !overview.projects.is_empty() {
                    sections.push(render_projects_section(
                        &overview.projects,
                        &overview.totals,
                        wide,
                        &theme,
                    ));
                }
            }
            None => sections.push(render_empty_state(self.loading, &theme)),
        }
        let pad_x = if wide {
            theme.spacing.s32
        } else {
            theme.spacing.s16
        };
        div()
            .id(("usage-view", id))
            .key_context(USAGE_VIEW_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.bg)
            .text_color(theme.fg)
            .font_family(theme.fonts.ui.clone())
            .child(header)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h(px(0.0))
                    .min_w(px(0.0))
                    .child(
                        div()
                            .id(("usage-main-scroll", id))
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll_handle)
                            .px(pad_x)
                            .pt(theme.spacing.s20)
                            .pb(theme.spacing.s48)
                            .child(
                                div()
                                    .w_full()
                                    .max_w(px(1020.0))
                                    .flex()
                                    .flex_col()
                                    .gap(theme.spacing.s24)
                                    .children(sections),
                            ),
                    )
                    .child(Scrollbar::vertical(
                        ("usage-main-scrollbar", id),
                        self.scroll_handle.clone(),
                    )),
            )
    }
}

/// Localized label for a [`UsagePeriod`] tab.
pub fn period_label(period: UsagePeriod) -> String {
    match period {
        UsagePeriod::Today => t!("usage-period-today"),
        UsagePeriod::Days7 => t!("usage-period-7d"),
        UsagePeriod::Days30 => t!("usage-period-30d"),
        UsagePeriod::AllTime => t!("usage-period-all"),
    }
}

/// Total billed + estimated tokens without double-counting cache or reasoning subsets.
/// Per `Usage` contract, `input_tokens` already includes cache reads/writes and
/// `output_tokens` already includes reasoning tokens.
pub fn total_tokens(rollup: &UsageRollup) -> u64 {
    rollup.input_tokens.saturating_add(rollup.output_tokens)
}

/// Prompt-cache hit percentage across `cache_read / max(input, cache_read)`.
pub fn cache_hit_percent(rollup: &UsageRollup) -> Option<u32> {
    if rollup.input_tokens == 0 {
        return None;
    }
    let denom = rollup.input_tokens.max(rollup.cache_read_tokens);
    Some(
        ((rollup.cache_read_tokens as f64 / denom as f64) * 100.0)
            .round()
            .clamp(0.0, 100.0) as u32,
    )
}

/// Decomposes a rollup into non-overlapping segments for the stacked token mix bar.
pub fn token_mix_segments(rollup: &UsageRollup) -> TokenMix {
    let cache_read = rollup.cache_read_tokens.min(rollup.input_tokens);
    let remaining_in = rollup.input_tokens.saturating_sub(cache_read);
    let cache_write = rollup.cache_write_tokens.min(remaining_in);
    let uncached_input = remaining_in.saturating_sub(cache_write);
    let reasoning = rollup.reasoning_tokens.min(rollup.output_tokens);
    let output = rollup.output_tokens.saturating_sub(reasoning);
    let total = total_tokens(rollup);
    TokenMix {
        uncached_input,
        cache_read,
        cache_write,
        output,
        reasoning,
        total,
    }
}

/// Combined billed + reference API-equivalent cost for sorting, shares, and charts.
pub fn effective_cost_usd(rollup: &UsageRollup) -> Option<f64> {
    let billed = rollup.cost_usd.filter(|v| v.is_finite() && *v >= 0.0);
    let est = rollup
        .estimated_api_cost_usd
        .filter(|v| v.is_finite() && *v > 0.0);
    match (billed, est) {
        (Some(b), Some(e)) => Some(b + e),
        (Some(b), None) => Some(b),
        (None, Some(e)) => Some(e),
        (None, None) => None,
    }
}

/// Formats KPI value + muted detail line for a rollup's cost card.
pub fn format_rollup_cost_kpi(rollup: &UsageRollup) -> (String, String) {
    let billed = rollup.cost_usd.filter(|v| v.is_finite());
    let est = rollup
        .estimated_api_cost_usd
        .filter(|v| v.is_finite() && *v > 0.0);
    match (billed, est) {
        (Some(b), None) => {
            let value = format_cost_usd(Some(b), rollup.unpriced_requests);
            let note = if rollup.unpriced_requests > 0 {
                t!("usage-unpriced-count", count = rollup.unpriced_requests)
            } else {
                t!("usage-summary-cost-note")
            };
            (value, note)
        }
        (None, Some(e)) => {
            let value = t!("usage-cost-about-api", cost = format_usd_value(e));
            let note = if rollup.unpriced_requests > 0 {
                t!(
                    "usage-summary-api-with-unpriced",
                    count = rollup.unpriced_requests
                )
            } else {
                t!("usage-summary-api-note")
            };
            (value, note)
        }
        (Some(b), Some(e)) => {
            let value = t!("usage-cost-about-api", cost = format_usd_value(b + e));
            let note = t!(
                "usage-summary-api-mixed-note",
                billed = format_usd_value(b),
                api = format_usd_value(e)
            );
            (value, note)
        }
        (None, None) if rollup.unpriced_requests > 0 => (
            t!("app-stats-cost-unpriced"),
            t!("usage-unpriced-count", count = rollup.unpriced_requests),
        ),
        (None, None) => ("—".to_owned(), t!("usage-summary-cost-note")),
    }
}

/// Formats a compact rollup cost cell and tone (`unpriced` is always muted, never yellow).
pub fn format_rollup_cost_compact(rollup: &UsageRollup) -> (String, CostStyle) {
    let billed = rollup.cost_usd.filter(|v| v.is_finite());
    let est = rollup
        .estimated_api_cost_usd
        .filter(|v| v.is_finite() && *v > 0.0);
    match (billed, est) {
        (Some(b), None) => {
            let text = format_cost_usd_compact(Some(b), rollup.unpriced_requests);
            (text, CostStyle::Billed)
        }
        (None, Some(e)) => (
            t!("usage-cost-about-api-compact", cost = format_usd_value(e)),
            CostStyle::EstimatedApi,
        ),
        (Some(b), Some(e)) => (
            t!(
                "usage-cost-about-api-compact",
                cost = format_usd_value(b + e)
            ),
            CostStyle::EstimatedApi,
        ),
        (None, None) if rollup.unpriced_requests > 0 => {
            (t!("app-stats-cost-unpriced"), CostStyle::Unpriced)
        }
        (None, None) => ("—".to_owned(), CostStyle::Empty),
    }
}

/// Builds a tooltip summary describing billed vs API-equivalent spend for a rollup.
pub fn format_rollup_cost_tooltip(rollup: &UsageRollup) -> String {
    let (val, note) = format_rollup_cost_kpi(rollup);
    if note.is_empty() || val == "—" {
        val
    } else {
        format!("{val} ({note})")
    }
}

/// Computes a row's share (`0.0..=1.0`) of `totals` using effective cost or tokens.
pub fn rollup_share(row: &UsageRollup, totals: &UsageRollup) -> f32 {
    if let (Some(rc), Some(tc)) = (effective_cost_usd(row), effective_cost_usd(totals))
        && tc > 0.0
    {
        return (rc / tc).clamp(0.0, 1.0) as f32;
    }
    let rt = total_tokens(row);
    let tt = total_tokens(totals);
    if tt == 0 {
        0.0
    } else {
        (rt as f64 / tt as f64).clamp(0.0, 1.0) as f32
    }
}

/// Builds a trailing `weeks`-column Monday-aligned contribution heatmap ending at `today`.
pub fn build_heatmap_grid(days: &[DailyUsagePoint], today: NaiveDate, weeks: usize) -> HeatmapGrid {
    let weeks = weeks.clamp(1, 53);
    let mut by_date: BTreeMap<NaiveDate, &UsageRollup> = BTreeMap::new();
    for pt in days {
        if let Ok(d) = NaiveDate::parse_from_str(&pt.day, "%Y-%m-%d") {
            by_date.insert(d, &pt.totals);
        }
    }

    // Align grid start to the Monday `weeks - 1` weeks before today's week.
    let days_from_monday = today.weekday().num_days_from_monday() as i64;
    let this_monday = today - Duration::days(days_from_monday);
    let grid_start = this_monday - Duration::weeks((weeks - 1) as i64);

    // Peak across displayed window (and stats across the trailing 365 days ending today).
    let year_start = today - Duration::days(364);
    let mut max_tokens = 0_u64;
    let mut active_days = 0_u32;
    let mut total_year_tokens = 0_u64;
    let mut window_tokens = 0_u64;
    let mut peak_day: Option<(String, u64)> = None;
    let mut longest_streak = 0_u32;
    let mut run = 0_u32;
    let mut cursor = year_start;
    while cursor <= today {
        let toks = by_date.get(&cursor).map(|r| total_tokens(r)).unwrap_or(0);
        if toks > 0 {
            active_days += 1;
            total_year_tokens = total_year_tokens.saturating_add(toks);
            if cursor >= grid_start {
                max_tokens = max_tokens.max(toks);
                window_tokens = window_tokens.saturating_add(toks);
            }
            if peak_day.as_ref().is_none_or(|(_, best)| toks > *best) {
                peak_day = Some((cursor.format("%Y-%m-%d").to_string(), toks));
            }
            run += 1;
            longest_streak = longest_streak.max(run);
        } else {
            run = 0;
        }
        cursor += Duration::days(1);
    }

    // Current streak: allow today to be empty so a streak doesn't reset every morning.
    let mut current_streak = 0_u32;
    let mut check = if by_date.get(&today).is_some_and(|r| total_tokens(r) > 0) {
        today
    } else {
        today - Duration::days(1)
    };
    while check >= year_start && by_date.get(&check).is_some_and(|r| total_tokens(r) > 0) {
        current_streak += 1;
        check -= Duration::days(1);
    }

    let daily_avg_tokens = if active_days > 0 {
        total_year_tokens / u64::from(active_days)
    } else {
        0
    };

    let mut grid_weeks = Vec::with_capacity(weeks);
    let mut prev_month: Option<u32> = None;
    for w in 0..weeks {
        let week_start = grid_start + Duration::weeks(w as i64);
        let month = week_start.month();
        let next_week_new_month =
            w == 0 && weeks > 1 && (week_start + Duration::weeks(1)).month() != month;
        let month_label = if prev_month != Some(month) && w + 1 < weeks && !next_week_new_month {
            prev_month = Some(month);
            Some(month_short(month))
        } else {
            prev_month.get_or_insert(month);
            None
        };
        let mut cells: [HeatmapCell; 7] = std::array::from_fn(|d| {
            let date = week_start + Duration::days(d as i64);
            let in_future = date > today;
            let totals = if in_future {
                UsageRollup::default()
            } else {
                by_date.get(&date).copied().cloned().unwrap_or_default()
            };
            let toks = total_tokens(&totals);
            let level = if in_future || toks == 0 || max_tokens == 0 {
                0
            } else {
                heatmap_level(toks, max_tokens)
            };
            HeatmapCell {
                date,
                day: date.format("%Y-%m-%d").to_string(),
                in_future,
                level,
                totals,
            }
        });
        // Ensure month transition inside the final column doesn't stay orphaned.
        let _ = &mut cells;
        grid_weeks.push(HeatmapWeek {
            month_label,
            days: cells,
        });
    }

    HeatmapGrid {
        weeks: grid_weeks,
        stats: HeatmapStats {
            current_streak,
            longest_streak,
            active_days,
            window_days: 365,
            peak_day,
            daily_avg_tokens,
            total_tokens: total_year_tokens,
            window_tokens,
        },
    }
}

/// Maps `tokens` against `max_tokens` onto discrete levels `1..=4` using a square-root
/// curve so moderate coding days remain visually distinct from a single huge spike.
fn heatmap_level(tokens: u64, max_tokens: u64) -> u8 {
    let ratio = (tokens as f64 / max_tokens as f64).clamp(0.0, 1.0).sqrt();
    if ratio < 0.28 {
        1
    } else if ratio < 0.52 {
        2
    } else if ratio < 0.78 {
        3
    } else {
        4
    }
}

fn month_short(month: u32) -> &'static str {
    match month {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        _ => "Dec",
    }
}

/// Compact USD cost formatter for narrow rollup table cells: uses `~$28.74` for
/// partial costs so dollar figures never truncate behind verbose prefixes.
pub fn format_cost_usd_compact(cost_usd: Option<f64>, unpriced_requests: u64) -> String {
    match cost_usd.filter(|v| v.is_finite()) {
        Some(cost) => {
            let formatted = format_usd_value(cost);
            if unpriced_requests > 0 {
                format!("~{formatted}")
            } else {
                formatted
            }
        }
        None if unpriced_requests > 0 => t!("app-stats-cost-unpriced"),
        None => "—".to_owned(),
    }
}

/// Formats a USD cost value cleanly without hiding unpriced requests.
pub fn format_cost_usd(cost_usd: Option<f64>, unpriced_requests: u64) -> String {
    match cost_usd.filter(|v| v.is_finite()) {
        Some(cost) => {
            let formatted = format_usd_value(cost);
            if unpriced_requests > 0 {
                t!("app-stats-cost-partial", cost = formatted)
            } else {
                formatted
            }
        }
        None if unpriced_requests > 0 => t!("app-stats-cost-unpriced"),
        None => "—".to_owned(),
    }
}

/// Formats a raw finite USD amount with precision adapted to magnitude.
pub fn format_usd_value(cost: f64) -> String {
    if !cost.is_finite() {
        return "—".to_owned();
    }
    let c = cost.max(0.0);
    if c > 0.0 && c < 0.01 {
        format!("${c:.4}")
    } else if c > 0.0 && c < 1.0 {
        format!("${c:.3}")
    } else {
        format!("${c:.2}")
    }
}

/// Formats a balance figure with a symbol for common currency codes.
pub fn format_balance_amount(amount: f64, currency: &str) -> String {
    if !amount.is_finite() {
        return "—".to_owned();
    }
    match currency.trim().to_ascii_uppercase().as_str() {
        "USD" => format!("${amount:.2}"),
        "CNY" | "JPY" => format!("¥{amount:.2}"),
        "EUR" => format!("€{amount:.2}"),
        "GBP" => format!("£{amount:.2}"),
        "" => format!("{amount:.2}"),
        other => format!("{amount:.2} {other}"),
    }
}

/// Computes the consumed fraction (`0.0..=1.0`) of a balance when total is positive and finite.
pub fn balance_used_fraction(balance: &ProviderBalanceInfo) -> Option<f32> {
    let total = balance.total.filter(|v| v.is_finite() && *v > 0.0)?;
    let used = match balance.used.filter(|v| v.is_finite()) {
        Some(u) => u,
        None => total - balance.available.filter(|v| v.is_finite())?,
    };
    Some((used / total).clamp(0.0, 1.0) as f32)
}

/// Builds a concise single-line summary for a [`ProviderBalanceInfo`].
pub fn format_balance_summary(balance: &ProviderBalanceInfo) -> String {
    let mut parts = Vec::new();
    if let Some(v) = balance.available.filter(|v| v.is_finite()) {
        parts.push(t!(
            "usage-balance-available",
            amount = format_balance_amount(v, &balance.currency)
        ));
    }
    if let Some(v) = balance.used.filter(|v| v.is_finite()) {
        parts.push(t!(
            "usage-balance-used",
            amount = format_balance_amount(v, &balance.currency)
        ));
    }
    if let Some(v) = balance.total.filter(|v| v.is_finite()) {
        parts.push(t!(
            "usage-balance-total",
            amount = format_balance_amount(v, &balance.currency)
        ));
    }
    if parts.is_empty() {
        "—".to_owned()
    } else {
        parts.join(" · ")
    }
}

/// Returns `(used_pct, remaining_pct)` clamped to `0..=100` (finite-safe).
pub fn quota_pct_pair(utilization: f64) -> (u32, u32) {
    if !utilization.is_finite() {
        return (0, 100);
    }
    let used = (utilization * 100.0).round().clamp(0.0, 100.0) as u32;
    (used, 100u32.saturating_sub(used))
}

/// Human countdown until a Unix-seconds quota reset timestamp.
pub fn format_reset_countdown(resets_at: i64, now_unix: i64) -> String {
    let left = resets_at.saturating_sub(now_unix);
    if left <= 0 {
        t!("usage-reset-now")
    } else {
        t!("usage-resets-in", left = duration_text(left))
    }
}

/// Relative timestamp string for `generated_at_ms`.
pub fn format_generated_at(generated_at_ms: u64, now_unix: i64) -> String {
    t!(
        "usage-updated-ago",
        ago = ago((generated_at_ms / 1_000) as i64, now_unix)
    )
}

/// Returns whether a provider row carries live quota, balance, credit, or error details.
pub fn has_live_provider_info(row: &ProviderUsageRow) -> bool {
    !row.rate_windows.is_empty()
        || row.balance.is_some()
        || row.reset_credits.as_ref().is_some_and(|c| c.supported)
        || row.quota_error.is_some()
}

/// Sorts providers with live quota/balance/credit/error rows first, then cost desc, then name.
pub fn sorted_providers(providers: &[ProviderUsageRow]) -> Vec<&ProviderUsageRow> {
    let mut rows: Vec<&ProviderUsageRow> = providers.iter().collect();
    rows.sort_by(|a, b| {
        has_live_provider_info(b)
            .cmp(&has_live_provider_info(a))
            .then_with(|| cmp_rollup_desc(&a.local, &b.local))
            .then_with(|| {
                a.display_name
                    .to_lowercase()
                    .cmp(&b.display_name.to_lowercase())
            })
    });
    rows
}

/// Sorts models by effective cost desc, then tokens desc, bounded to [`MAX_MODEL_ROWS`].
pub fn sorted_models(models: &[ModelUsageRow]) -> Vec<&ModelUsageRow> {
    let mut rows: Vec<&ModelUsageRow> = models.iter().collect();
    rows.sort_by(|a, b| cmp_rollup_desc(&a.totals, &b.totals).then_with(|| a.route.cmp(&b.route)));
    rows.truncate(MAX_MODEL_ROWS);
    rows
}

/// Sorts projects by effective cost desc, then tokens desc, bounded to [`MAX_PROJECT_ROWS`].
pub fn sorted_projects(projects: &[ProjectUsageRow]) -> Vec<&ProjectUsageRow> {
    let mut rows: Vec<&ProjectUsageRow> = projects.iter().collect();
    rows.sort_by(|a, b| cmp_rollup_desc(&a.totals, &b.totals).then_with(|| a.cwd.cmp(&b.cwd)));
    rows.truncate(MAX_PROJECT_ROWS);
    rows
}

/// Returns the most recent [`MAX_DAILY_POINTS`] daily points in chronological order.
pub fn recent_daily_points(daily: &[DailyUsagePoint]) -> &[DailyUsagePoint] {
    &daily[daily.len().saturating_sub(MAX_DAILY_POINTS)..]
}

fn default_trend_metric(points: &[DailyUsagePoint]) -> TrendMetric {
    if points
        .iter()
        .any(|p| effective_cost_usd(&p.totals).is_some_and(|c| c > 0.0))
    {
        TrendMetric::Cost
    } else {
        TrendMetric::Tokens
    }
}

/// Computes normalized bar fractions (`0.0..=1.0`) for daily points: `(fractions, is_cost, max)`.
pub fn daily_bar_fractions(points: &[DailyUsagePoint]) -> (Vec<f32>, bool, f64) {
    daily_bar_fractions_for(points, default_trend_metric(points))
}

/// Computes normalized bar fractions (`0.0..=1.0`) for an explicit [`TrendMetric`].
pub fn daily_bar_fractions_for(
    points: &[DailyUsagePoint],
    metric: TrendMetric,
) -> (Vec<f32>, bool, f64) {
    let use_cost = metric == TrendMetric::Cost;
    let raw: Vec<f64> = points
        .iter()
        .map(|p| {
            if use_cost {
                effective_cost_usd(&p.totals).unwrap_or(0.0)
            } else {
                total_tokens(&p.totals) as f64
            }
        })
        .collect();
    let max_val = raw.iter().copied().fold(0.0_f64, f64::max);
    if max_val <= 0.0 {
        return (vec![0.0; points.len()], use_cost, 0.0);
    }
    let fractions = raw
        .into_iter()
        .map(|v| {
            if v <= 0.0 {
                0.0
            } else {
                ((v / max_val) as f32).clamp(0.03, 1.0)
            }
        })
        .collect();
    (fractions, use_cost, max_val)
}

fn cmp_rollup_desc(a: &UsageRollup, b: &UsageRollup) -> Ordering {
    let ca = effective_cost_usd(a).unwrap_or(-1.0);
    let cb = effective_cost_usd(b).unwrap_or(-1.0);
    cb.total_cmp(&ca)
        .then_with(|| total_tokens(b).cmp(&total_tokens(a)))
        .then_with(|| b.requests.cmp(&a.requests))
}

#[cfg(test)]
#[path = "usage_tests.rs"]
mod usage_tests;
