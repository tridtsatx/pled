use std::collections::BTreeMap;

use pled_harness_auth::flows::devin::{DEFAULT_API_SERVER_URL, DEVIN_API_URL, DEVIN_WEBAPP_URL};
use pled_harness_auth::store::{Account, AuthStore};
use pled_harness_provider::ProviderError;

use super::{DevinValidation, build_devin_account, classify_devin_validation_error};

#[test]
fn classifies_401_as_rejected_and_region_block_as_region_blocked() {
    assert!(matches!(
        classify_devin_validation_error(&ProviderError::Auth("401: unauthorized".into())),
        DevinValidation::Rejected(_)
    ));
    assert!(matches!(
        classify_devin_validation_error(&ProviderError::Auth("invalid api key".into())),
        DevinValidation::Rejected(_)
    ));
    assert!(matches!(
        classify_devin_validation_error(&ProviderError::Http {
            status: 401,
            message: "Unauthorized".into()
        }),
        DevinValidation::Rejected(_)
    ));

    assert_eq!(
        classify_devin_validation_error(&ProviderError::Auth(
            "403: Access denied by Cloudflare".into()
        )),
        DevinValidation::RegionBlocked
    );
    assert_eq!(
        classify_devin_validation_error(&ProviderError::Auth(
            "service is not available in your region".into()
        )),
        DevinValidation::RegionBlocked
    );
    assert_eq!(
        classify_devin_validation_error(&ProviderError::Http {
            status: 451,
            message: "Unavailable For Legal Reasons".into()
        }),
        DevinValidation::RegionBlocked
    );
    assert_eq!(
        classify_devin_validation_error(&ProviderError::Transport("connection reset".into())),
        DevinValidation::RegionBlocked
    );
    assert_eq!(
        classify_devin_validation_error(&ProviderError::RegionBlocked {
            provider: "devin".into()
        }),
        DevinValidation::RegionBlocked
    );
}

#[test]
fn build_devin_account_matches_browser_login_shape_and_numbers_without_overwriting() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = AuthStore::new_empty(dir.path().join("auth.json"));

    let first = build_devin_account(
        &store,
        "devin-session-token$first",
        &BTreeMap::new(),
        "",
        true,
    )
    .unwrap();
    assert_eq!(first.label, "devin-1");
    assert_eq!(first.kind, "oauth");
    assert_eq!(first.access, "devin-session-token$first");
    assert_eq!(
        first.extra.get("api_server_url").and_then(|v| v.as_str()),
        Some(DEFAULT_API_SERVER_URL)
    );
    assert_eq!(
        first
            .extra
            .get("devin_webapp_host")
            .and_then(|v| v.as_str()),
        Some(DEVIN_WEBAPP_URL)
    );
    assert_eq!(
        first.extra.get("devin_api_url").and_then(|v| v.as_str()),
        Some(DEVIN_API_URL)
    );
    store.upsert("devin", first);

    let mut extra = BTreeMap::new();
    extra.insert(
        "api_server_url".to_owned(),
        "https://server.enterprise.windsurf.com".to_owned(),
    );
    let second =
        build_devin_account(&store, "devin-session-token$second", &extra, "", true).unwrap();
    assert_eq!(second.label, "devin-2");
    assert_eq!(
        second.extra.get("api_server_url").and_then(|v| v.as_str()),
        Some("https://server.enterprise.windsurf.com")
    );

    // Same token reuses the existing label instead of creating devin-2 again.
    let same = build_devin_account(
        &store,
        "devin-session-token$first",
        &BTreeMap::new(),
        "",
        true,
    )
    .unwrap();
    assert_eq!(same.label, "devin-1");

    // Existing non-empty extra key unknown to Devin is refused.
    let mut bad = BTreeMap::new();
    bad.insert("arbitrary".to_owned(), "https://example.com".to_owned());
    assert!(build_devin_account(&store, "devin-session-token$x", &bad, "", true).is_err());

    let _: Account = second;
}

#[test]
fn validate_url_rejects_non_https_and_ssrf_targets() {
    for good in [
        "https://server.enterprise.windsurf.com",
        "https://api.devin.ai/v1",
        "https://example.com:8443/path",
    ] {
        assert!(
            super::validate_url("api_server_url", good).is_ok(),
            "{good}"
        );
    }
    for bad in [
        "http://api.devin.ai",
        "https://127.0.0.1",
        "https://127.0.0.1:8080/v1",
        "https://localhost/v1",
        "https://sub.localhost/v1",
        "https://[::1]/v1",
        "https://[::ffff:127.0.0.1]/v1",
        "https://169.254.169.254/latest/meta-data",
        "https://metadata.google.internal/computeMetadata/v1",
        "https://10.0.0.1",
        "https://172.16.0.1",
        "https://192.168.1.1",
        "https://100.64.0.1",
        "https://[fc00::1]",
        "https://[fe80::1]",
        "https://2130706433",
        "https://0x7f000001",
        "https://127.1",
        "https://user@api.devin.ai",
        "https://api.devin.ai?x=1",
        "https://api.devin.ai#frag",
        "https://api.devin.ai\\evil",
    ] {
        assert!(
            super::validate_url("api_server_url", bad).is_err(),
            "expected rejection for {bad}"
        );
    }
}
