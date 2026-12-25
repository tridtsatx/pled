use pled_harness_types::{BillingUnit, PriceStep, PriceSteps};

use super::*;

thread_local! {
    pub(in crate::economy) static STEPS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

#[test]
fn break_even_stops_on_the_first_tie() {
    let mut i = inputs(100_000);
    i.tariff = Tariff::Requests;
    STEPS.set(0);
    assert_eq!(cut_break_even(&i, &cut(20_000, 2_000)), Some(1));
    assert_eq!(STEPS.get(), 2, "one step of each branch");
    STEPS.set(0);
    assert_eq!(compact_break_even(&inputs(200_000)), Some(5));
    assert_eq!(STEPS.get(), 10);
}

/// Claude Sonnet 5.5, USD per million tokens (5-minute cache: write 1.25× input, read 5%).
fn sonnet() -> StepPrices {
    StepPrices {
        input: 2.0,
        output: 10.0,
        cache_read: 0.10,
        cache_write: 2.50,
    }
}

/// Money only, warm cache, no growth: the setting of the 2026-12-07 measurements.
fn inputs(context: u32) -> Inputs {
    Inputs {
        tariff: Tariff::Api(Prices::flat(sonnet())),
        weights: Weights {
            time_per_s: 0.0,
            quota: 1.0,
        },
        rewrite_tokens_per_s: DEFAULT_REWRITE_TOKENS_PER_S,
        cache: CacheOdds {
            now: 1.0,
            first: 1.0,
            later: 1.0,
        },
        context,
        reusable: context,
        overhead: 0,
        window: 1_000_000,
        ceiling: 0.85,
        reply_reserve: 0,
        quality: None,
        horizon: 10,
        growth: 0,
        output_per_request: 0,
        lambda: 0.0,
        compacted: 5_000,
        summary: Some(Summary {
            rates: RouteRates {
                tariff: Tariff::Api(Prices::flat(sonnet())),
                rewrite_tokens_per_s: DEFAULT_REWRITE_TOKENS_PER_S,
                output_tokens_per_s: DEFAULT_OUTPUT_TOKENS_PER_S,
            },
            input: context,
            reusable: context,
            output: 5_000,
        }),
    }
}

fn cut(removed: u32, rewrite: u32) -> Cut {
    Cut {
        removed,
        rewrite,
        lost_reasoning: 0,
    }
}

/// N* = T_eff·(w−r)/(R·r), the closed form of the deletion threshold.
fn closed_form(rewrite: f64, removed: f64) -> f64 {
    let p = sonnet();
    rewrite * (p.cache_write - p.cache_read) / (removed * p.cache_read)
}

#[test]
fn deletion_thresholds_match_the_measured_scenarios() {
    // A pair of messages (3.5K) cut near the end (A2), deep (A3), deep with a milestone (B).
    for (rewrite, expected) in [(10_400, 71.0), (67_800, 465.0), (50_400, 345.0)] {
        let closed = closed_form(f64::from(rewrite), 3_500.0);
        assert!((closed - expected).abs() < 1.0, "{rewrite}: {closed}");
        let n = cut_break_even(&inputs(73_600), &cut(3_500, rewrite));
        assert_eq!(n, Some(closed.ceil() as u32), "T_eff={rewrite}");
    }
}

#[test]
fn compaction_pays_off_in_about_four_requests() {
    // Sonnet 5.5, C = 200K, S = 5K, before λ: (C·r + S·p_out + S·w) / ((C−S)·r) ≈ 4.2.
    let p = sonnet();
    let closed =
        (200.0 * p.cache_read + 5.0 * p.output + 5.0 * p.cache_write) / (195.0 * p.cache_read);
    assert!((4.0..4.5).contains(&closed), "{closed}");
    assert_eq!(compact_break_even(&inputs(200_000)), Some(5));

    let mut i = inputs(200_000);
    i.horizon = 4;
    assert_eq!(decide(&i, None).verdict, Verdict::Keep);
    i.horizon = 5;
    assert_eq!(decide(&i, None).verdict, Verdict::Compact);
}

#[test]
fn information_loss_delays_compaction() {
    let mut i = inputs(200_000);
    i.lambda = 0.25;
    assert!(compact_break_even(&i) > Some(5));
}

#[test]
fn a_cold_cache_makes_any_cut_pay_at_once() {
    let mut i = inputs(73_600);
    i.cache.first = 0.0;
    // Compaction out of the race: this is about the cut.
    i.compacted = 73_600;
    let deep = cut(3_500, 67_800);
    assert_eq!(cut_break_even(&i, &deep), Some(1));
    i.horizon = 1;
    assert_eq!(decide(&i, Some(cut_cost(&i, &deep))).verdict, Verdict::Cut);

    // The same cut on a warm cache waits for its 465 requests.
    i.cache.first = 1.0;
    i.horizon = 100;
    assert_eq!(decide(&i, Some(cut_cost(&i, &deep))).verdict, Verdict::Keep);
}

#[test]
fn a_price_step_ahead_favours_compacting_before_it() {
    let mut i = inputs(250_000);
    i.horizon = 20;
    i.growth = 5_000;
    i.lambda = 1.0;
    i.compacted = 20_000;
    assert_eq!(
        decide(&i, None).verdict,
        Verdict::Keep,
        "{}",
        decide(&i, None)
    );

    // Double prices over 272K.
    let Tariff::Api(prices) = &mut i.tariff else {
        unreachable!()
    };
    prices.0.steps = PriceSteps::from_steps([PriceStep {
        above_input_tokens: 272_000,
        input_per_m: 4.0,
        output_per_m: 20.0,
        cache_read_per_m: Some(0.20),
        cache_write_per_m: Some(5.0),
    }]);
    assert_eq!(
        decide(&i, None).verdict,
        Verdict::Compact,
        "{}",
        decide(&i, None)
    );
}

/// The review's counterexample (gpt-6.2-sol: $2/$10 up to 272K, $4/$15 over; reads
/// 0.1 / 0.2, writes 2.5 / 5.0): at C = 280K a cut of 20K brings the next prompt to 260K,
/// back under the step. Priced at the step C pays, the cut looked dearer than keeping.
#[test]
fn a_cut_back_under_a_price_step_pays_the_lower_step() {
    let mut i = inputs(280_000);
    i.tariff = Tariff::Api(Prices(pled_harness_types::Pricing {
        input_per_m: 2.0,
        output_per_m: 10.0,
        cache_read_per_m: Some(0.1),
        cache_write_per_m: Some(2.5),
        steps: PriceSteps::from_steps([PriceStep {
            above_input_tokens: 272_000,
            input_per_m: 4.0,
            output_per_m: 15.0,
            cache_read_per_m: Some(0.2),
            cache_write_per_m: Some(5.0),
        }]),
    }));
    i.growth = 2_000;
    i.horizon = 1;
    i.compacted = 280_000;
    let c = cut(20_000, 5_000);
    let d = decide(&i, Some(cut_cost(&i, &c)));
    // First request: 280K read vs 255K read + 5K written. Only the second grows.
    assert!((d.keep - 0.056).abs() < 1e-9, "{d}");
    assert!((d.cut.unwrap() - 0.038).abs() < 1e-9, "{d}");
    i.horizon = 2;
    let next = decide(&i, Some(cut_cost(&i, &c)));
    assert!((next.keep - 0.122).abs() < 1e-9, "{next}");
    assert!((next.cut.unwrap() - 0.069).abs() < 1e-9, "{next}");
    assert_eq!(d.verdict, Verdict::Cut, "{d}");
}

#[test]
fn ceilings_force_compaction() {
    let mut i = inputs(900_000);
    i.horizon = 0;
    assert_eq!(decide(&i, None).verdict, Verdict::Forced(Ceiling::Window));
    let mut i = inputs(150_000);
    i.horizon = 0;
    i.quality = Some(128_000);
    assert_eq!(decide(&i, None).verdict, Verdict::Forced(Ceiling::Quality));
}

#[test]
fn request_counted_plans_never_pay_for_pruning() {
    let mut i = inputs(400_000);
    i.tariff = Tariff::Requests;
    i.summary.as_mut().unwrap().rates.tariff = i.tariff;
    i.horizon = 500;
    let big = cut(200_000, 10_000);
    let d = decide(&i, Some(cut_cost(&i, &big)));
    assert_eq!(d.verdict, Verdict::Keep, "{d}");
    assert_eq!(cut_break_even(&i, &big), Some(1), "a cut costs no request");

    // Waiting still counts: uncached prefill of a cold cache is shorter after the cut.
    i.weights.time_per_s = 0.01;
    i.cache.later = 0.5;
    // A compaction that barely shrinks: it costs a request and saves almost nothing.
    i.compacted = 399_000;
    assert_eq!(decide(&i, Some(cut_cost(&i, &big))).verdict, Verdict::Cut);
}

#[test]
fn keep_pays_the_compaction_its_ceiling_forces() {
    // 50K under the 850K ceiling at 25K a request: keep is forced to compact after two
    // requests, mid-work. Compacting now, at a subtask boundary, is cheaper over the
    // work ahead even though two requests alone would not pay it back.
    let mut i = inputs(800_000);
    i.growth = 25_000;
    i.lambda = 0.02;
    i.compacted = 20_000;
    i.horizon = 2;
    assert_eq!(
        decide(&i, None).verdict,
        Verdict::Keep,
        "{}",
        decide(&i, None)
    );
    i.horizon = 20;
    assert_eq!(
        decide(&i, None).verdict,
        Verdict::Compact,
        "{}",
        decide(&i, None)
    );
}

#[test]
fn a_cold_summary_reads_at_the_write_price_and_waits_for_its_output() {
    let mut i = inputs(100_000);
    i.cache.now = 0.0;
    i.lambda = 0.0;
    let p = sonnet();
    let money = (100_000.0 * p.cache_write + 5_000.0 * p.output) / PER_M;
    assert!((i.compact_once().unwrap() - money).abs() < 1e-12);
    // With a time weight, the S tokens' generation counts beside the prefill.
    i.weights.time_per_s = 0.01;
    let wait = 100_000.0 / DEFAULT_REWRITE_TOKENS_PER_S + 5_000.0 / DEFAULT_OUTPUT_TOKENS_PER_S;
    assert!((i.compact_once().unwrap() - money - 0.01 * wait).abs() < 1e-9);
}

#[test]
fn quotas_never_count_reference_dollars_as_tokens_or_requests() {
    let mut i = inputs(100_000);
    i.horizon = 1;
    i.output_per_request = 200;
    i.weights.quota = 2.0;
    for (unit, keep) in [
        (Tariff::Api(Prices::flat(sonnet())), 0.012),
        (Tariff::Proxy(Prices::flat(sonnet())), 0.024),
        (Tariff::Requests, 2.0),
        (Tariff::Tokens, 200_400.0),
    ] {
        i.tariff = unit;
        let d = decide(&i, None);
        assert!((d.keep - keep).abs() < 1e-10, "{unit:?} {d}");
        if unit.billing() != BillingUnit::Money {
            assert_eq!(d.compact, None, "USD summary cannot be added to {unit:?}");
        }
    }
    assert!(unit_label(BillingUnit::Unknown).contains("proxy"));
}

#[test]
fn no_future_request_cannot_pay_for_history_edits() {
    let mut i = inputs(200_000);
    i.horizon = 0;
    let cost = cut_cost(&i, &cut(190_000, 0));
    assert_eq!(decide(&i, Some(cost)).verdict, Verdict::Keep);
}

#[test]
fn a_cold_flash_summary_changes_the_choice_but_wait_and_loss_can_reverse_it() {
    let mut i = inputs(200_000);
    i.horizon = 2;
    assert_eq!(decide(&i, None).verdict, Verdict::Keep);
    let summary = i.summary.as_mut().unwrap();
    summary.input = 20_000;
    summary.reusable = 0;
    let flash = |cache_write| {
        Tariff::Api(Prices::flat(StepPrices {
            input: 0.1,
            output: 0.4,
            cache_read: 0.01,
            cache_write,
        }))
    };
    summary.rates.tariff = flash(0.2);
    // 20k cold writes + 5k output, then 5k written and 5k read on the main model.
    let d = decide(&i, None);
    assert!((d.compact.unwrap() - 0.019).abs() < 1e-10, "{d}");
    assert_eq!(d.verdict, Verdict::Compact);
    i.lambda = super::super::horizon::LAMBDA_BOUNDARY;
    assert_eq!(decide(&i, None).verdict, Verdict::Compact);
    i.lambda = LAMBDA_MID_WORK;
    assert_eq!(decide(&i, None).verdict, Verdict::Keep);
    i.lambda = 0.0;
    i.weights.time_per_s = 0.01;
    assert_eq!(decide(&i, None).verdict, Verdict::Keep);
    i.weights.time_per_s = 0.0;
    i.summary.as_mut().unwrap().rates.tariff = flash(5.0);
    assert_eq!(decide(&i, None).verdict, Verdict::Keep);
}

#[test]
fn compaction_that_cannot_shrink_is_not_offered() {
    let mut i = inputs(4_000);
    i.compacted = 5_000;
    assert_eq!(decide(&i, None).compact, None);
    assert_eq!(compact_break_even(&i), None);
}

#[test]
fn soft_pressure_on_1m_window_lets_warm_cache_cut_win_before_compaction_cliff() {
    let mut i = inputs(400_000);
    i.horizon = 20;
    let c = cut(30_000, 40_000);
    let keep: f64 = i.keep_branch(i.horizon).sum();
    let raw_cut = cut_cost(&i, &c);
    assert!(
        raw_cut > keep,
        "without pressure bonus, warm-cache cut is dearer than keep: {raw_cut} vs {keep}"
    );
    let bonus = cut_pressure_bonus(
        &i,
        c.removed,
        super::super::horizon::context_pressure(i.context, i.window),
    );
    assert!(bonus > 0.0);
    assert!(
        raw_cut - bonus < keep,
        "with pressure bonus at 400K on 1M window, cut wins well before 80% cliff"
    );
    assert_eq!(cut_pressure_bonus(&i, c.removed, 0.0), 0.0);
    i.tariff = Tariff::Requests;
    assert_eq!(cut_pressure_bonus(&i, c.removed, 1.0), 0.0);
}
