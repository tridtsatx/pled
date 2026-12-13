use super::*;
use pled_harness_types::pricing::{PriceStep, PriceSteps};

#[test]
fn the_budget_counts_both_tasks_density_and_the_tariff_at_each_prompt_not_the_total() {
    let mut o = Options::new(7, "2026-12-11".into());
    let tariff = Pricing {
        input_per_m: 1.0,
        output_per_m: 2.0,
        steps: PriceSteps::from_steps([PriceStep {
            above_input_tokens: 500_000,
            input_per_m: 3.0,
            output_per_m: 4.0,
            ..Default::default()
        }]),
        ..Default::default()
    };
    let base = estimate(&o, true, None, Some(tariff));
    assert_eq!((base.requests, base.output), (44, 14_928));
    o.quality = true;
    let total = estimate(&o, true, Some(1_048_576), Some(tariff));
    assert_eq!(total.requests - base.requests, 25);
    assert_eq!(total.input - base.input, 14_405_000);
    assert_eq!(total.output - base.output, 102_400);
    let delta = total.usd.unwrap() - base.usd.unwrap();
    let expected = 4.505 + 9.9 * 3.0 + (13.0 * 2.0 + 12.0 * 4.0) * 4096.0 / 1e6;
    assert!((delta - expected).abs() < 1e-8, "{delta}");
}

#[test]
fn ttl_budgets_the_refinement_and_a_loop_does_not_budget_direct_probes() {
    let mut o = Options::new(7, "2026-12-11".into());
    let base = estimate(&o, false, None, None);
    assert_eq!((base.requests, base.input), (12, 797_700));
    assert_eq!(base.usd, None);
    o.ttl = true;
    let total = estimate(&o, false, None, None);
    assert_eq!(total.requests - base.requests, 18);
    assert_eq!(total.input - base.input, 146_400);
}
