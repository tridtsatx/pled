use super::*;
use pled_harness_types::{PriceKind, Pricing};

fn options() -> Options {
    let mut o = Options::new(1, "2026-12-11".into());
    o.quality = true;
    o.ttl = true;
    o
}

fn info(provider: &str, model: &str) -> ModelInfo {
    ModelInfo {
        route: ModelRoute::new(provider, model),
        pricing: Some(Pricing {
            input_per_m: 2.,
            output_per_m: 10.,
            ..Default::default()
        }),
        ..Default::default()
    }
}

#[test]
fn calibrate_rejects_unknown_channels_cli_impersonation_and_invalid_quality_before_spending() {
    for (provider, loop_id) in [
        ("foreign", None),
        ("anthropic", Some("claude-sub")),
        ("anthropic", Some("anthropic")),
        ("antigravity", None),
        ("antigravity", Some("claude-sub")),
    ] {
        assert!(preview(&info(provider, "m"), loop_id, &options(), Some(400_000)).is_err());
    }
    let api = info("anthropic", "claude-opus-5-5");
    assert!(preview(&api, None, &options(), None).is_err());
    let mut o = options();
    o.quality_seeds = 0;
    assert!(preview(&api, None, &o, Some(400_000)).is_err());
    assert!(
        preview(
            &info("alibaba-token-plan", "qwen4-coder"),
            None,
            &options(),
            Some(400_000)
        )
        .is_err()
    );
}

#[test]
fn calibrate_estimate_distinguishes_api_charges_from_plan_quota_and_cli_sessions() {
    let mut api = info("anthropic", "claude-opus-5-5");
    let text = preview(&api, None, &options(), Some(1_048_576)).unwrap();
    for part in [
        "anthropic/claude-opus-5-5",
        "cut",
        "TTL",
        "25/50/75/90%",
        "1000000",
        "3 seeds",
        "USD",
        "117616",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    api.pricing = None;
    assert!(
        preview(&api, None, &options(), Some(400_000))
            .unwrap()
            .contains("USD unknown")
    );
    let mut plan = info("openai", "gpt-6.2-sol");
    plan.price_kind = PriceKind::PlanReference;
    let text = preview(&plan, None, &options(), Some(400_000)).unwrap();
    assert!(text.contains("quota") && !text.contains("USD"), "{text}");
    let cli = info("antigravity", "gemini-4-neon");
    let text = preview(&cli, Some("antigravity"), &options(), Some(400_000)).unwrap();
    assert!(
        text.contains("CLI") && !text.contains("USD") && !text.contains("cut"),
        "{text}"
    );
}

#[test]
fn calibrate_prints_before_consent_and_eof_does_not_authorize_spending() {
    for (answer, approved) in [("", false), ("no\n", false), ("yes\n", true)] {
        let mut output = Vec::new();
        let result = confirm("estimate: 500 tokens", answer.as_bytes(), &mut output);
        assert_eq!(result.is_ok(), approved);
        assert!(
            String::from_utf8(output)
                .unwrap()
                .starts_with("estimate: 500 tokens")
        );
    }
}
