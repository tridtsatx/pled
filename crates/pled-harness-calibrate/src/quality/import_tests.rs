use super::*;
use pled_harness_provider::cache_priors::{CachePriors, Channel, InternalQuality};

const SAMPLE: &str = r#"{"route":"anthropic/claude-opus-5-5","channel":"api_key","evidence":{"source":"RULER fixture v1","measured_at":"2026-12-10","min_tokens":32000,"max_tokens":64000,"accuracy":0.875}}"#;

#[test]
fn same_model_on_two_plans_never_shares_observations() {
    let json = SAMPLE
        .replace(
            "anthropic/claude-opus-5-5",
            "opencode-go/deepseek-v4.1-flash",
        )
        .replace("api_key", "subscription");
    let table = CachePriors::parse(&import(&format!("[{json}]")).unwrap()).unwrap();
    let go = table
        .quality("opencode-go/deepseek-v4.1-flash", Channel::Subscription)
        .unwrap();
    let qwen = table
        .quality(
            "alibaba-token-plan/deepseek-v4.1-flash",
            Channel::Subscription,
        )
        .unwrap();
    assert_eq!(go.external.len(), 1);
    assert!(qwen.external.is_empty());
    assert_eq!(go.internal, InternalQuality::Unknown);
    assert!(matches!(qwen.internal, InternalQuality::Observed { .. }));
}

#[test]
fn import_is_deterministic_exact_and_never_promotes_a_score_to_a_threshold() {
    let second = SAMPLE.replace("RULER", "MRCR");
    let text = import(&format!("[{SAMPLE},{second}]")).unwrap();
    assert_eq!(text, import(&format!("[{second},{SAMPLE}]")).unwrap());
    let table = CachePriors::parse(&text).unwrap();
    let row = table
        .quality("anthropic/claude-opus-5-5", Channel::ApiKey)
        .unwrap();
    assert_eq!(row.external.len(), 2);
    let observation = &row.external[1];
    assert_eq!(observation.source, "RULER fixture v1");
    assert_eq!(observation.measured_at, "2026-12-10");
    assert_eq!(
        (observation.min_tokens, observation.max_tokens),
        (32_000, 64_000)
    );
    assert_eq!(observation.accuracy, 0.875);
    assert_eq!(row.internal, InternalQuality::Unknown);
    assert_eq!(
        table
            .profile("anthropic", "claude-opus-5-5")
            .quality_threshold_tokens,
        None
    );
    assert!(
        table
            .quality("anthropic/claude-opus-5-5", Channel::Cli)
            .is_none()
    );
    assert!(
        table
            .quality("claude-sub/claude-opus-5-5", Channel::Cli)
            .is_none()
    );
    assert!(
        table
            .quality("anthropic/claude-opus-5-5-20261210", Channel::ApiKey)
            .is_none()
    );
}

#[test]
fn mismatches_duplicates_and_bad_provenance_reject_the_whole_import() {
    for (from, to) in [
        ("api_key", "cli"),
        ("api_key", "unknown"),
        ("anthropic", "foreign"),
        ("opus-5-5", "opus-5-5-extra"),
        ("opus-5-5", "*"),
        ("RULER fixture v1", " "),
        ("2026-12-10", "2026-02-29"),
        ("32000", "65000"),
        ("0.875", "1.1"),
        ("0.875", "0.3"),
        ("0.875", "0.875,\"quality_threshold_tokens\":40000"),
    ] {
        let bad = SAMPLE.replace(from, to);
        assert!(import(&format!("[{SAMPLE},{bad}]")).is_err(), "{bad}");
    }
}

#[test]
fn matrix_distinguishes_the_plan_and_cli_from_api_models() {
    let table = CachePriors::builtin();
    for (provider, channel, models) in [
        (
            "anthropic",
            Channel::ApiKey,
            &["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5"][..],
        ),
        (
            "openai",
            Channel::Subscription,
            &["gpt-6.2-sol", "gpt-6.2-terra"],
        ),
        ("antigravity", Channel::Cli, &["gemini-4-neon"]),
        (
            "alibaba-token-plan",
            Channel::Subscription,
            &["qwen4-max", "deepseek-v4.1-flash"],
        ),
        (
            "opencode-go",
            Channel::Subscription,
            &["glm-5.3", "glm-5.3-flash", "kimi-k3", "minimax-m4"],
        ),
        ("devin", Channel::Subscription, &["swe-2-1"]),
    ] {
        for model in models {
            let route = format!("{provider}/{model}");
            let row = table
                .quality(&route, channel)
                .unwrap_or_else(|| panic!("{route}"));
            assert!(row.external.is_empty());
            assert_eq!(
                table.profile(provider, model).quality_threshold_tokens,
                None
            );
        }
    }
    for slot in ["alibaba-token-plan/qwen4-coder", "cerebras/qwen3.8"] {
        let row = &table.quality_matrix()[slot];
        assert!(row.pending_id);
        assert_eq!(row.internal, InternalQuality::Unknown);
        assert!(table.quality(slot, row.channel).is_none());
    }
    assert!(
        table
            .quality("openai/gpt-6.2-sol", Channel::ApiKey)
            .is_none()
    );
    assert!(
        table
            .quality("antigravity/gemini-4-neon", Channel::ApiKey)
            .is_none()
    );
    assert!(
        table
            .quality("alibaba-token-plan-cn/qwen4-max", Channel::Subscription)
            .is_none()
    );
}
