use pled_harness_types::{CacheGranularity, MidEditLoss};

use super::*;

#[test]
fn glob_matches_stars_and_ignores_case() {
    assert!(glob_match("*", "anything"));
    assert!(glob_match("claude-opus-5-*", "Claude-Opus-5-5"));
    assert!(glob_match(
        "deepseek-v4*-flash*",
        "deepseek-v4.1-flash-1017"
    ));
    assert!(glob_match("a*b*c", "aXXbYYc"));
    assert!(glob_match("gpt-6", "gpt-6"));
    assert!(!glob_match("gpt-6", "gpt-6-2"));
    assert!(!glob_match("a*b", "ac"));
    assert!(!glob_match("", "x"));
    assert!(glob_match("", ""));
}

#[test]
fn the_shipped_table_parses_and_every_row_names_its_source() {
    let table = CachePriors::parse(DATA).unwrap();
    assert!(!table.entries().is_empty());
    for entry in table.entries() {
        assert!(!entry.source.trim().is_empty(), "{}", entry.model);
        assert!(
            entry.measured_at.len() == 10 && entry.measured_at.matches('-').count() == 2,
            "{}: measured_at must be YYYY-MM-DD",
            entry.model
        );
    }
    assert!(!CachePriors::builtin().entries().is_empty());
}

#[test]
fn the_first_matching_row_wins_and_an_unknown_route_gets_the_default() {
    let table = CachePriors::parse(
        r#"
        [[entry]]
        provider = "anthropic"
        model = "claude-*"
        source = "a"
        measured_at = "2026-01-01"
        ttl_secs = 300
        p_hit = 0.5

        [[entry]]
        model = "claude-*"
        source = "b"
        measured_at = "2026-01-01"
        ttl_secs = 99
        "#,
    )
    .unwrap();
    assert_eq!(table.profile("anthropic", "claude-x").ttl_secs, Some(300));
    assert_eq!(table.profile("anthropic", "claude-x").p_hit, 0.5);
    assert_eq!(table.profile("other", "claude-x").ttl_secs, Some(99));
    assert_eq!(table.profile("other", "gpt"), CacheProfile::default());
}

#[test]
fn granularity_and_mid_edit_read_from_toml() {
    let table = CachePriors::parse(
        r#"
        [[entry]]
        model = "m"
        source = "s"
        measured_at = "2026-01-01"
        granularity = { kind = "step", tokens = 128 }
        mid_edit = "requires_reasoning"
        "#,
    )
    .unwrap();
    let profile = table.profile("p", "m");
    assert_eq!(profile.granularity, CacheGranularity::Step { tokens: 128 });
    assert_eq!(profile.mid_edit, MidEditLoss::RequiresReasoning);
}

#[test]
fn an_unknown_field_is_an_error_not_a_silent_default() {
    let err = CachePriors::parse(
        r#"
        [[entry]]
        model = "m"
        source = "s"
        measured_at = "2026-01-01"
        tll_secs = 5
        "#,
    );
    assert!(err.is_err());
}

#[test]
fn a_measured_profile_round_trips_through_toml() {
    let profile = CacheProfile {
        ttl_secs: Some(960),
        granularity: CacheGranularity::Breakpoints {
            lookback_blocks: 20,
            max_breakpoints: 4,
        },
        p_hit: 0.8,
        rewrite_tokens_per_s: Some(23_000),
        mid_edit: MidEditLoss::Rejected,
        quality_threshold_tokens: Some(400_000),
        quality_source: Some("pled calibrate".to_string()),
        ..CacheProfile::default()
    };
    let entry =
        PriorEntry::from_profile("anthropic", "m", "pled calibrate", "2026-12-11", &profile);
    let text = to_toml(std::slice::from_ref(&entry)).unwrap();
    assert!(text.contains("p_hit = 0.8\n"), "{text}");
    let back = CachePriors::parse(&text).unwrap();
    assert_eq!(back.entries(), [entry]);
    assert_eq!(back.profile("anthropic", "m"), profile);
    for invalid in [
        text.replace("api_key", "cli"),
        text.replace("anthropic", "*"),
        text.replace("model = \"m\"", "model = \"m*\""),
        text.replace("2026-12-11", "2026-13-11"),
        text.replace(
            "quality_source = \"pled calibrate\"",
            "quality_source = \"\"",
        ),
        format!("unknown = [\"quality_threshold_tokens\"]\n{text}"),
    ] {
        assert!(CachePriors::parse(&invalid).is_err(), "{invalid}");
    }
}

#[test]
fn unknown_channels_do_not_inherit_measurements_or_ttl_from_other_routes() {
    let table = CachePriors::builtin();
    for provider in ["mystery", "claude-sub", "antigravity"] {
        assert_eq!(
            table.profile(provider, "gpt-6.2-sol"),
            CacheProfile::default()
        );
        assert_eq!(
            table.profile(provider, "deepseek-v4.1-flash"),
            CacheProfile::default()
        );
    }
    assert_eq!(table.profile("openai", "gpt-6.2-sol").ttl_secs, Some(1800));
    assert_eq!(
        table.profile("alibaba-token-plan-cn", "qwen4-max").ttl_secs,
        None
    );
}

#[test]
fn a_row_keeps_what_the_provider_documents_where_it_states_nothing() {
    // Haiku 5.5's shipped row leaves `mid_edit` unknown: Anthropic's documented `Rejected`
    // must survive it, or a cut would send thinking the API refuses.
    let documented = crate::cache_hints::anthropic("claude-haiku-5-5");
    let table = CachePriors::builtin();
    let profile = table.profile_over("anthropic", "claude-haiku-5-5", documented.clone());
    assert_eq!(profile.mid_edit, MidEditLoss::Rejected);
    assert_eq!(profile.ttl_secs, Some(300));
    // No row: the documented profile as is.
    assert_eq!(
        table.profile_over("nobody", "unknown-model", documented.clone()),
        documented
    );
}
