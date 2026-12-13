use super::*;
use crate::model::ModelRoute;

#[test]
fn empty_allowlist_allows_everything() {
    let route = ModelRoute::new("opencode", "big-pickle");
    assert!(!is_active(&[]));
    assert!(is_provider_allowed(&[], "opencode"));
    assert!(is_model_allowed(&[], &route));
    assert!(check_model_allowed(&[], &route).is_ok());
}

#[test]
fn exact_and_wildcard_matching() {
    let allowed = vec!["devin/swe-2-1".to_owned(), "openrouter/*".to_owned()];
    assert!(is_active(&allowed));
    assert!(is_provider_allowed(&allowed, "devin"));
    assert!(is_provider_allowed(&allowed, "openrouter"));
    assert!(!is_provider_allowed(&allowed, "opencode"));

    assert!(is_model_allowed(
        &allowed,
        &ModelRoute::new("devin", "swe-2-1")
    ));
    assert!(!is_model_allowed(
        &allowed,
        &ModelRoute::new("devin", "claude-4-sonnet")
    ));
    assert!(is_model_allowed(
        &allowed,
        &ModelRoute::new("openrouter", "openai/gpt-5.5")
    ));
    assert!(!is_model_allowed(
        &allowed,
        &ModelRoute::new("opencode", "big-pickle")
    ));

    let err =
        check_model_allowed(&allowed, &ModelRoute::new("opencode", "big-pickle")).unwrap_err();
    assert!(err.contains("opencode/big-pickle"), "{err}");
    assert!(err.contains("allowed_models"), "{err}");
    assert!(err.contains("devin/swe-2-1"), "{err}");
}

#[test]
fn validate_entry_accepts_exact_and_provider_wildcard_only() {
    assert_eq!(validate_entry("devin/swe-2-1").unwrap(), "devin/swe-2-1");
    assert_eq!(
        validate_entry(" openrouter/openai/gpt-5.5 ").unwrap(),
        "openrouter/openai/gpt-5.5"
    );
    assert_eq!(validate_entry("devin/*").unwrap(), "devin/*");

    for bad in [
        "",
        "   ",
        "swe-2-1",
        "devin/",
        "/swe-2-1",
        "*/*",
        "*/swe-2-1",
        "devin/swe-*",
        "devin/swe 2.1",
        "devin/swe\x1b[2J",
    ] {
        assert!(validate_entry(bad).is_err(), "expected error for {bad:?}");
    }
}
