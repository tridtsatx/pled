use super::*;

fn usage(input: u64, output: u64, read: u64, write: u64) -> Usage {
    Usage {
        input_tokens: input,
        output_tokens: output,
        reasoning_tokens: 0,
        cache_read_tokens: read,
        cache_write_tokens: write,
    }
}

fn step(above: u32, input: f64, output: f64) -> PriceStep {
    PriceStep {
        above_input_tokens: above,
        input_per_m: input,
        output_per_m: output,
        ..PriceStep::default()
    }
}

/// gpt-6.2-sol: $2/$10 up to 272K, $4/$15 over, cache read 0.1 / 0.2.
fn sol() -> Pricing {
    Pricing {
        input_per_m: 2.0,
        output_per_m: 10.0,
        cache_read_per_m: Some(0.1),
        cache_write_per_m: Some(2.5),
        steps: PriceSteps::from_steps([PriceStep {
            cache_read_per_m: Some(0.2),
            cache_write_per_m: Some(5.0),
            ..step(272_000, 4.0, 15.0)
        }]),
    }
}

#[test]
fn cost() {
    let p = Pricing {
        input_per_m: 1.0,
        output_per_m: 2.0,
        cache_read_per_m: Some(0.1),
        ..Pricing::default()
    };
    let cost = p.cost_usd(&usage(1_000_000, 500_000, 500_000, 0));
    assert!((cost - (0.5 + 1.0 + 0.05)).abs() < 1e-9);
}

#[test]
fn reasoning_is_part_of_the_output_and_billed_once() {
    let p = Pricing {
        input_per_m: 1.0,
        output_per_m: 10.0,
        ..Pricing::default()
    };
    // The OpenAI fixture: 42 completion tokens, 18 of them reasoning.
    let mut u = usage(0, 42, 0, 0);
    u.reasoning_tokens = 18;
    assert!((p.cost_usd(&u) - 42.0 * 10.0 / 1e6).abs() < 1e-12);
}

#[test]
fn cost_takes_cache_writes_out_of_the_input_rate() {
    let p = Pricing {
        input_per_m: 1.0,
        output_per_m: 2.0,
        cache_read_per_m: Some(0.1),
        cache_write_per_m: Some(1.25),
        ..Pricing::default()
    };
    // 1M prompt: 200k uncached, 500k read, 300k written.
    let u = usage(1_000_000, 0, 500_000, 300_000);
    assert!((p.cost_usd(&u) - (0.2 + 0.05 + 0.375)).abs() < 1e-9);

    // An unknown write rate is charged as plain input, not as free.
    let p = Pricing {
        cache_write_per_m: None,
        ..p
    };
    assert!((p.cost_usd(&u) - (0.2 + 0.05 + 0.3)).abs() < 1e-9);
}

#[test]
fn a_prompt_over_the_threshold_is_billed_entirely_at_the_step() {
    let p = sol();
    // At the threshold: still the base price.
    let at = p.cost_usd(&usage(272_000, 1_000, 0, 0));
    assert!((at - (272_000.0 / 1e6 * 2.0 + 1_000.0 / 1e6 * 10.0)).abs() < 1e-9);
    // One token over: every token, input and output, at the step.
    let over = p.cost_usd(&usage(272_001, 1_000, 0, 0));
    assert!((over - (272_001.0 / 1e6 * 4.0 + 1_000.0 / 1e6 * 15.0)).abs() < 1e-9);
    // Cache reads count towards the prompt size and use the step's rate.
    let cached = p.cost_usd(&usage(300_000, 0, 250_000, 0));
    assert!((cached - (50_000.0 / 1e6 * 4.0 + 250_000.0 / 1e6 * 0.2)).abs() < 1e-9);
}

#[test]
fn prices_at_picks_the_highest_crossed_step() {
    let p = Pricing {
        input_per_m: 0.144,
        output_per_m: 0.574,
        steps: PriceSteps::from_steps([
            step(256_000, 0.717, 3.584),
            step(32_000, 0.216, 0.861),
            step(128_000, 0.359, 1.434),
        ]),
        ..Pricing::default()
    };
    assert_eq!(p.prices_at(0).input_per_m, 0.144);
    assert_eq!(p.prices_at(32_000).input_per_m, 0.144);
    assert_eq!(p.prices_at(32_001).input_per_m, 0.216);
    assert_eq!(p.prices_at(200_000).input_per_m, 0.359);
    assert_eq!(p.prices_at(u64::MAX).input_per_m, 0.717);
    // The cache rates fall back to each step's own input rate.
    assert_eq!(p.prices_at(200_000).cache_read_per_m, 0.359);
}

#[test]
fn next_step_above_is_the_nearest_uncrossed_threshold() {
    let p = sol();
    let (at, prices) = p.next_step_above(10).expect("a step ahead");
    assert_eq!(at, 272_000);
    assert_eq!(prices.output_per_m, 15.0);
    // Exactly at the threshold is not over it yet.
    assert_eq!(p.next_step_above(272_000).map(|(at, _)| at), Some(272_000));
    assert_eq!(p.next_step_above(272_001), None);
    assert_eq!(Pricing::default().next_step_above(0), None);

    let two = Pricing {
        steps: PriceSteps::from_steps([step(100, 1.0, 1.0), step(200, 2.0, 2.0)]),
        ..Pricing::default()
    };
    assert_eq!(two.next_step_above(100).map(|(at, _)| at), Some(100));
    assert_eq!(two.next_step_above(101).map(|(at, _)| at), Some(200));
}

#[test]
fn steps_are_cleaned_sorted_and_capped() {
    let steps = PriceSteps::from_steps([
        step(300, 3.0, 3.0),
        step(0, 9.0, 9.0),
        step(100, -1.0, 1.0),
        step(100, f64::NAN, 1.0),
        step(200, 2.0, 2.0),
        step(200, 8.0, 8.0),
        step(100, 1.0, 1.0),
        step(400, 4.0, 4.0),
    ]);
    let got: Vec<u32> = steps
        .as_slice()
        .iter()
        .map(|s| s.above_input_tokens)
        .collect();
    assert_eq!(got, [100, 200, 300]);
    assert_eq!(steps.as_slice()[1].input_per_m, 2.0);
    assert!(PriceSteps::from_steps([]).is_empty());
}

#[test]
fn serde_keeps_old_data_valid_and_round_trips_steps() {
    // A price written before steps existed.
    let old: Pricing = serde_json::from_str(r#"{"input_per_m":1.0,"output_per_m":2.0}"#).unwrap();
    assert!(old.steps.is_empty());
    // A flat price does not grow a `steps` key.
    let json = serde_json::to_value(old).unwrap();
    assert!(json.get("steps").is_none(), "{json}");

    let p = sol();
    let back: Pricing = serde_json::from_value(serde_json::to_value(p).unwrap()).unwrap();
    assert_eq!(back, p);

    // A config file's list is cleaned up on read.
    let p: Pricing = serde_json::from_str(
        r#"{"input_per_m":1.0,"steps":[{"above_input_tokens":0,"input_per_m":5.0},
            {"above_input_tokens":50,"input_per_m":2.0,"output_per_m":3.0}]}"#,
    )
    .unwrap();
    assert_eq!(p.steps.as_slice().len(), 1);
    assert_eq!(p.prices_at(51).input_per_m, 2.0);
}
