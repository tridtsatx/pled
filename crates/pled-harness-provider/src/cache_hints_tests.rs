use pled_harness_types::{CacheGranularity, MidEditLoss};

use super::{anthropic, compat, openai};

#[test]
fn anthropic_minimums_follow_the_documented_table() {
    assert_eq!(anthropic("claude-opus-4-6").min_cacheable_tokens, 4096);
    assert_eq!(
        anthropic("claude-haiku-4-5-20251001").min_cacheable_tokens,
        4096
    );
    assert_eq!(anthropic("claude-opus-4.7").min_cacheable_tokens, 2048);
    assert_eq!(anthropic("claude-sonnet-4-6").min_cacheable_tokens, 1024);
    assert_eq!(anthropic("claude-sonnet-5").min_cacheable_tokens, 1024);
    assert_eq!(anthropic("claude-sonnet-5-5").min_cacheable_tokens, 512);
    assert_eq!(anthropic("claude-opus-5-5").min_cacheable_tokens, 512);
    assert_eq!(anthropic("claude-unknown").min_cacheable_tokens, 1024);
}

#[test]
fn anthropic_profile_is_breakpoints_with_both_lifetimes() {
    let p = anthropic("claude-sonnet-4-6");
    assert_eq!(
        p.granularity,
        CacheGranularity::Breakpoints {
            lookback_blocks: 20,
            max_breakpoints: 4
        }
    );
    assert_eq!((p.ttl_secs, p.ttl_long_secs), (Some(300), Some(3600)));
    assert_eq!(p.mid_edit, MidEditLoss::Rejected);
}

#[test]
fn openai_steps_of_128() {
    let p = openai("gpt-5.6");
    assert_eq!(p.granularity, CacheGranularity::Step { tokens: 128 });
    assert_eq!(p.ttl_secs, Some(1800));
}

#[test]
fn compat_picks_the_vendor_by_host_or_gateway_prefix() {
    assert_eq!(
        compat("https://api.deepseek.com", "deepseek-v4-pro").map(|p| p.mid_edit),
        Some(MidEditLoss::RequiresReasoning)
    );
    assert_eq!(
        compat(
            "https://generativelanguage.googleapis.com/v1beta/openai",
            "gemini-3-pro"
        )
        .map(|p| (p.granularity, p.min_cacheable_tokens)),
        Some((CacheGranularity::ExactToken, 4096))
    );
    let via_router = compat(
        "https://openrouter.ai/api/v1",
        "anthropic/claude-sonnet-4-6",
    );
    assert_eq!(
        via_router.as_ref().map(|p| p.mid_edit),
        Some(MidEditLoss::None)
    );
    assert!(matches!(
        via_router.map(|p| p.granularity),
        Some(CacheGranularity::Breakpoints { .. })
    ));
    assert!(compat("https://openrouter.ai/api/v1", "meta/llama").is_none());
    assert!(compat("http://localhost:11434/v1", "llama3").is_none());
}
