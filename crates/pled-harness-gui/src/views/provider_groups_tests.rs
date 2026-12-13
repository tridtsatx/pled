use pled_harness_types::AuthState;

use super::provider_groups::*;
use super::settings_logic::ProviderRowAction;

fn attention() -> AuthState {
    AuthState::NeedsAttention {
        reason: "expired".to_owned(),
    }
}

#[test]
fn vendor_comes_from_the_brand_table_and_falls_back_to_the_id() {
    for id in [
        "alibaba",
        "alibaba-cn",
        "alibaba-coding-plan",
        "alibaba-coding-plan-cn",
        "alibaba-token-plan",
        "alibaba-token-plan-cn",
    ] {
        assert_eq!(vendor_key(id, None), "qwen", "{id}");
    }
    assert_eq!(vendor_key("openai", None), vendor_key("codex", None));
    // Sub-brands join the vendor that owns them.
    assert_eq!(vendor_key("moonshot", None), vendor_key("kimi-code", None));
    assert_eq!(vendor_key("claude-code", None), "anthropic");
    assert_eq!(vendor_key("zhipuai", None), "zai");
    assert_eq!(vendor_key("agy", None), "gemini");
    // A custom entry on a vendor endpoint joins that vendor.
    assert_eq!(
        vendor_key("mine", Some("https://api.deepseek.com/v1")),
        "deepseek"
    );
    // No brand: its own group, keyed by the (lower-cased) id.
    assert_eq!(vendor_key("Synthetic", None), "synthetic");
}

#[test]
fn connected_first_then_attention_then_signed_out_then_local() {
    use ProviderRowAction::*;
    let mut rows = [
        (LocalNoSignIn, AuthState::Configured),
        (SignedOut, AuthState::NotConfigured),
        (ExternalCli, AuthState::NotConfigured),
        (SignedOut, attention()),
        (ExternalCli, AuthState::Configured),
        (SignedIn, AuthState::Configured),
    ];
    rows.sort_by_key(|(a, s)| row_rank(*a, s));
    let ranks: Vec<u8> = rows.iter().map(|(a, s)| row_rank(*a, s)).collect();
    assert_eq!(ranks, [0, 1, 3, 4, 5, 6]);
    assert!(is_connected(rows[0].0, &rows[0].1));
    assert!(is_connected(rows[1].0, &rows[1].1));
    assert!(!is_connected(LocalNoSignIn, &AuthState::Configured));
    assert!(!is_connected(SignedOut, &attention()));
}

#[test]
fn groups_follow_their_best_row_and_keep_the_row_order() {
    // (vendor, connected), already in rank order: the connected ones first.
    let rows = vec![
        ("zai", true),
        ("qwen", true),
        ("openai", false),
        ("qwen", false),
        ("qwen", false),
        ("zai", false),
    ];
    let groups = group_by_vendor(rows, |r| r.0.to_owned(), |r| r.1);
    let summary: Vec<(&str, usize, usize)> = groups
        .iter()
        .map(|g| (g.key.as_str(), g.connected, g.items.len()))
        .collect();
    assert_eq!(summary, [("zai", 1, 2), ("qwen", 1, 3), ("openai", 0, 1)]);
    assert_eq!(
        groups[1].items,
        [("qwen", true), ("qwen", false), ("qwen", false)]
    );
}

#[test]
fn no_rows_no_groups() {
    let groups = group_by_vendor(Vec::<u8>::new(), |_| String::new(), |_| false);
    assert!(groups.is_empty());
}

#[test]
fn a_group_opens_when_connected_and_the_click_flips_it() {
    assert!(
        !group_open(0, false, false),
        "signed-out vendors start collapsed"
    );
    assert!(
        group_open(2, false, false),
        "a vendor with a sign-in starts open"
    );
    assert!(group_open(0, true, false), "clicked open");
    assert!(!group_open(2, true, false), "clicked closed");
    assert!(group_open(0, false, true), "an open editor keeps it open");
    assert!(group_open(2, true, true), "even over a click to close");
}
