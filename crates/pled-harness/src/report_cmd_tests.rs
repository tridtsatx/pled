use std::borrow::Cow;
use std::io::Cursor;

use pled_harness_auth::store::{Account, AuthStore};
use pled_harness_types::{Config, McpServerConfig, ProviderConfig};

use super::{build_standalone_audit_ctx, resolve_text};

#[test]
fn resolve_text_prefers_arg_and_reads_piped_stdin() {
    let text = resolve_text(Some("hello ".into()), Cursor::new("ignored"), false).unwrap();
    assert_eq!(text, "hello");

    let piped = resolve_text(Some("-".into()), Cursor::new("  from stdin \n"), true).unwrap();
    assert_eq!(piped, "from stdin");

    let auto_piped = resolve_text(None, Cursor::new("auto body"), false).unwrap();
    assert_eq!(auto_piped, "auto body");

    let tty_empty = resolve_text(None, Cursor::new("ignored"), true).unwrap();
    assert_eq!(tty_empty, "");
}

#[test]
fn standalone_audit_context_collects_config_auth_and_mcp_secrets() {
    let mut cfg = Config::default();
    cfg.providers.insert(
        "mycorp".into(),
        ProviderConfig {
            api_key: Some("corp_key_secret_123456".into()),
            ..Default::default()
        },
    );
    let mut mcp = McpServerConfig::default();
    mcp.headers.insert(
        "Authorization".into(),
        "Bearer mcp_hdr_secret_abcdef".into(),
    );
    mcp.env
        .insert("API_TOKEN".into(), "mcp_env_secret_987654".into());
    cfg.mcp.servers.insert("internal_mcp".into(), mcp);

    let dir = tempfile::tempdir().unwrap();
    let mut auth = AuthStore::new_empty(dir.path().join("auth.json"));
    auth.upsert(
        "openai",
        Account {
            label: "work".into(),
            kind: "oauth".into(),
            access: "oauth_access_secret_xyz123".into(),
            refresh: Some("oauth_refresh_secret_xyz999".into()),
            expires_at: None,
            email: None,
            extra: Default::default(),
        },
    );

    let ctx = build_standalone_audit_ctx(&cfg, Some(&auth), None);
    for secret in [
        "corp_key_secret_123456",
        "mcp_hdr_secret_abcdef",
        "mcp_env_secret_987654",
        "oauth_access_secret_xyz123",
        "oauth_refresh_secret_xyz999",
    ] {
        assert!(
            matches!(ctx.secrets.redact(secret), Cow::Owned(_)),
            "secret not collected: {secret}"
        );
    }
    assert!(ctx.custom_names.iter().any(|n| n == "mycorp"));
    assert!(ctx.custom_names.iter().any(|n| n == "internal_mcp"));
}
