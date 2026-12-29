use std::cell::RefCell;
use std::rc::Rc;

use gpui::{AppContext, TestAppContext};
use pled_harness_types::{
    DailyUsagePoint, ModelUsageRow, ProjectUsageRow, ProviderBalanceInfo, ProviderUsageRow,
    RateWindowInfo, ResetCredit, ResetCredits, UsageOverview, UsagePeriod, UsageRollup,
};

use super::{
    MAX_DAILY_POINTS, MAX_MODEL_ROWS, MAX_PROJECT_ROWS, UsageView, UsageViewEvent,
    balance_used_fraction, cache_hit_percent, daily_bar_fractions, format_balance_amount,
    format_cost_usd, format_usd_value, quota_pct_pair, recent_daily_points, sorted_models,
    sorted_projects, sorted_providers, total_tokens,
};

fn rollup(
    input: u64,
    output: u64,
    cache_read: u64,
    cost: Option<f64>,
    unpriced: u64,
) -> UsageRollup {
    UsageRollup {
        input_tokens: input,
        output_tokens: output,
        reasoning_tokens: 0,
        cache_read_tokens: cache_read,
        cache_write_tokens: 0,
        requests: 1,
        unpriced_requests: unpriced,
        cost_usd: cost,
    }
}

#[test]
fn token_and_cache_rollups_handle_zero_and_saturation() {
    let empty = UsageRollup::default();
    assert_eq!(total_tokens(&empty), 0);
    assert_eq!(cache_hit_percent(&empty), None);

    let full = UsageRollup {
        input_tokens: 200,
        output_tokens: 50,
        reasoning_tokens: 25,
        cache_read_tokens: 800,
        cache_write_tokens: 100,
        requests: 4,
        unpriced_requests: 0,
        cost_usd: Some(0.5),
    };
    assert_eq!(total_tokens(&full), 1_175);
    assert_eq!(cache_hit_percent(&full), Some(80));

    let saturated = UsageRollup {
        input_tokens: u64::MAX,
        output_tokens: 10,
        ..UsageRollup::default()
    };
    assert_eq!(total_tokens(&saturated), u64::MAX);
}

#[test]
fn currency_and_cost_formatting_handle_edge_values() {
    assert_eq!(format_usd_value(0.0), "$0.00");
    assert_eq!(format_usd_value(0.0042), "$0.0042");
    assert_eq!(format_usd_value(0.256), "$0.256");
    assert_eq!(format_usd_value(12.345), "$12.35");
    assert_eq!(format_usd_value(f64::NAN), "—");
    assert_eq!(format_cost_usd(None, 0), "—");
    assert_eq!(format_cost_usd(Some(1.5), 0), "$1.50");

    assert_eq!(format_balance_amount(10.5, "USD"), "$10.50");
    assert_eq!(format_balance_amount(42.0, "cny"), "¥42.00");
    assert_eq!(format_balance_amount(5.25, "EUR"), "€5.25");
    assert_eq!(format_balance_amount(3.0, "CHF"), "3.00 CHF");
    assert_eq!(format_balance_amount(f64::INFINITY, "USD"), "—");
}

#[test]
fn balance_fraction_and_quota_pairs_clamp_safely() {
    let from_used = ProviderBalanceInfo {
        currency: "USD".to_owned(),
        available: None,
        total: Some(100.0),
        used: Some(25.0),
        note: None,
    };
    assert_eq!(balance_used_fraction(&from_used), Some(0.25));

    let from_avail = ProviderBalanceInfo {
        currency: "USD".to_owned(),
        available: Some(40.0),
        total: Some(100.0),
        used: None,
        note: None,
    };
    assert_eq!(balance_used_fraction(&from_avail), Some(0.6));

    let invalid = ProviderBalanceInfo {
        currency: "USD".to_owned(),
        available: Some(5.0),
        total: Some(0.0),
        used: None,
        note: None,
    };
    assert_eq!(balance_used_fraction(&invalid), None);

    assert_eq!(quota_pct_pair(0.0), (0, 100));
    assert_eq!(quota_pct_pair(0.37), (37, 63));
    assert_eq!(quota_pct_pair(1.4), (100, 0));
    assert_eq!(quota_pct_pair(-0.2), (0, 100));
    assert_eq!(quota_pct_pair(f64::NAN), (0, 100));
}

#[test]
fn daily_bar_fractions_switch_between_cost_and_token_scales() {
    let cost_points = vec![
        DailyUsagePoint {
            day: "2026-12-01".to_owned(),
            totals: rollup(100, 50, 0, Some(2.0), 0),
        },
        DailyUsagePoint {
            day: "2026-12-02".to_owned(),
            totals: rollup(100, 50, 0, Some(1.0), 0),
        },
        DailyUsagePoint {
            day: "2026-12-03".to_owned(),
            totals: rollup(0, 0, 0, Some(0.0), 0),
        },
    ];
    let (fracs, is_cost, max_val) = daily_bar_fractions(&cost_points);
    assert!(is_cost);
    assert_eq!(max_val, 2.0);
    assert_eq!(fracs, vec![1.0, 0.5, 0.0]);

    let token_points = vec![
        DailyUsagePoint {
            day: "2026-12-01".to_owned(),
            totals: rollup(100, 100, 0, None, 1),
        },
        DailyUsagePoint {
            day: "2026-12-02".to_owned(),
            totals: rollup(500, 500, 0, None, 1),
        },
    ];
    let (fracs, is_cost, max_val) = daily_bar_fractions(&token_points);
    assert!(!is_cost);
    assert_eq!(max_val, 1_000.0);
    assert_eq!(fracs, vec![0.2, 1.0]);
}

#[test]
fn sorting_and_bounds_cap_tables_and_daily_window() {
    let providers = vec![
        ProviderUsageRow {
            provider: "openrouter".to_owned(),
            display_name: "OpenRouter".to_owned(),
            auth_kind: "api_key".to_owned(),
            signed_in: true,
            local: rollup(100, 50, 0, Some(10.0), 0),
            ..ProviderUsageRow::default()
        },
        ProviderUsageRow {
            provider: "claude-sub".to_owned(),
            display_name: "Claude".to_owned(),
            auth_kind: "external_cli".to_owned(),
            signed_in: true,
            rate_windows: vec![RateWindowInfo {
                id: "five_hour".to_owned(),
                utilization: 0.25,
                resets_at: None,
            }],
            local: rollup(10, 10, 0, None, 1),
            ..ProviderUsageRow::default()
        },
    ];
    let ordered = sorted_providers(&providers);
    assert_eq!(ordered[0].provider, "claude-sub");
    assert_eq!(ordered[1].provider, "openrouter");

    let daily: Vec<DailyUsagePoint> = (0..(MAX_DAILY_POINTS + 15))
        .map(|i| DailyUsagePoint {
            day: format!("day-{i:03}"),
            totals: UsageRollup::default(),
        })
        .collect();
    let recent = recent_daily_points(&daily);
    assert_eq!(recent.len(), MAX_DAILY_POINTS);
    assert_eq!(recent[0].day, "day-015");

    let models: Vec<ModelUsageRow> = (0..(MAX_MODEL_ROWS + 10))
        .map(|i| ModelUsageRow {
            route: format!("p/m-{i:03}"),
            provider: "p".to_owned(),
            model: format!("m-{i:03}"),
            totals: rollup(i as u64, 0, 0, Some(i as f64), 0),
        })
        .collect();
    let top_models = sorted_models(&models);
    assert_eq!(top_models.len(), MAX_MODEL_ROWS);
    assert_eq!(top_models[0].model, format!("m-{:03}", MAX_MODEL_ROWS + 9));

    let projects: Vec<ProjectUsageRow> = (0..(MAX_PROJECT_ROWS + 5))
        .map(|i| ProjectUsageRow {
            cwd: format!("/work/proj-{i:03}"),
            sessions: 1,
            totals: rollup(i as u64, 0, 0, None, 0),
        })
        .collect();
    assert_eq!(sorted_projects(&projects).len(), MAX_PROJECT_ROWS);
}

#[gpui::test]
fn usage_view_period_switch_refresh_and_two_step_redeem_emit_events(cx: &mut TestAppContext) {
    let events = Rc::new(RefCell::new(Vec::new()));
    let captured = events.clone();
    let window = cx.add_empty_window();

    let (view, _sub) = window.update(|window, cx| {
        let initial = UsageOverview {
            period: UsagePeriod::Days30,
            generated_at_ms: 1_700_000_000_000,
            providers: vec![ProviderUsageRow {
                provider: "openai".to_owned(),
                display_name: "OpenAI".to_owned(),
                auth_kind: "oauth".to_owned(),
                signed_in: true,
                reset_credits: Some(ResetCredits {
                    provider: "openai".to_owned(),
                    supported: true,
                    available: 2,
                    credits: vec![ResetCredit {
                        id: "c1".to_owned(),
                        expires_at: Some(1_700_010_000),
                    }],
                }),
                ..ProviderUsageRow::default()
            }],
            ..UsageOverview::default()
        };
        let view = cx.new(|cx| UsageView::with_overview(initial, window, cx));
        let sub = cx.subscribe(&view, move |_, event: &UsageViewEvent, _| {
            captured.borrow_mut().push(event.clone());
        });
        view.update(cx, |view, cx| {
            view.select_period(UsagePeriod::Days7, cx);
            view.request_refresh(cx);
            // First press arms confirmation; second emits RedeemResetCredit.
            view.press_redeem("openai", cx);
            assert_eq!(view.armed_redeem_provider(), Some("openai"));
            view.press_redeem("openai", cx);
            assert_eq!(view.armed_redeem_provider(), None);
        });
        (view, sub)
    });

    assert_eq!(
        *events.borrow(),
        vec![
            UsageViewEvent::SelectPeriod(UsagePeriod::Days7),
            UsageViewEvent::Refresh {
                period: UsagePeriod::Days7,
                refresh_quotas: true,
            },
            UsageViewEvent::RedeemResetCredit {
                provider: "openai".to_owned(),
            },
        ]
    );

    window.update(|_window, cx| {
        view.update(cx, |view, cx| {
            view.apply_reset_credits(
                ResetCredits {
                    provider: "openai".to_owned(),
                    supported: true,
                    available: 0,
                    credits: Vec::new(),
                },
                cx,
            );
            let credits = view
                .overview()
                .and_then(|o| o.providers.first())
                .and_then(|p| p.reset_credits.as_ref());
            assert_eq!(credits.map(|c| c.available), Some(0));
        });
    });
}
