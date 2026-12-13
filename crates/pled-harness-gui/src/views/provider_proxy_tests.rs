use pled_harness_types::ProviderConfig;

use super::provider_proxy::*;

#[test]
fn mode_follows_stored_value() {
    assert_eq!(proxy_mode_of(None), ProxyMode::Inherit);
    assert_eq!(proxy_mode_of(Some("None")), ProxyMode::Direct);
    assert_eq!(proxy_mode_of(Some("http://p:8080")), ProxyMode::Custom);
}

#[test]
fn value_for_mode_round_trips() {
    assert_eq!(proxy_value_for(ProxyMode::Inherit, "junk"), Ok(None));
    assert_eq!(
        proxy_value_for(ProxyMode::Direct, ""),
        Ok(Some("none".to_owned()))
    );
    let url = " socks5h://127.0.0.1:1080 ";
    let value = proxy_value_for(ProxyMode::Custom, url).expect("valid");
    assert_eq!(value.as_deref(), Some("socks5h://127.0.0.1:1080"));
    assert_eq!(proxy_mode_of(value.as_deref()), ProxyMode::Custom);
}

#[test]
fn custom_mode_validates_url() {
    assert!(proxy_value_for(ProxyMode::Custom, "").is_err());
    assert!(proxy_value_for(ProxyMode::Custom, "none").is_err());
    assert!(proxy_value_for(ProxyMode::Custom, "ftp://p:21").is_err());
    assert!(proxy_value_for(ProxyMode::Custom, "not a url").is_err());
}

#[test]
fn summary_hides_password() {
    assert_eq!(proxy_summary(None, None), "Proxy: inherit (env)");
    assert_eq!(proxy_summary(Some("none"), None), "Proxy: direct");
    assert_eq!(
        proxy_summary(None, Some("http://g:3128")),
        "Proxy: inherit (http://g:3128)"
    );
    assert_eq!(
        proxy_summary(Some("http://user:secret@p:8080"), None),
        "Proxy: http://user:***@p:8080"
    );
}

#[test]
fn reset_key_drops_proxy_only_overlay() {
    assert_eq!(proxy_reset_key("devin", None), "providers.devin.proxy");
    let overlay = ProviderConfig {
        proxy: Some("none".to_owned()),
        ..ProviderConfig::default()
    };
    assert_eq!(proxy_reset_key("devin", Some(&overlay)), "providers.devin");
    let custom = ProviderConfig {
        base_url: "https://api.example/v1".to_owned(),
        proxy: Some("none".to_owned()),
        ..ProviderConfig::default()
    };
    assert_eq!(proxy_reset_key("gw", Some(&custom)), "providers.gw.proxy");
}

#[test]
fn the_proxy_line_shows_only_when_it_is_not_the_default() {
    assert!(!proxy_line_visible(None, None));
    assert!(!proxy_line_visible(None, Some("  ")));
    assert!(proxy_line_visible(Some("none"), None));
    assert!(proxy_line_visible(Some("socks5://h:1080"), None));
    assert!(proxy_line_visible(None, Some("http://g:3128")));
}
