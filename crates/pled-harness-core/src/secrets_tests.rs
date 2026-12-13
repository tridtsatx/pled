use std::collections::BTreeMap;

use pled_harness_auth::store::{Account, AuthStore};
use pled_harness_tools::{ToolError, ToolOutput};
use pled_harness_types::{Config, McpServerConfig, ProviderConfig};

use super::{redact_tool_result, refuse_labelled_input, secret_set};

const KEY: &str = "sk-bubna-test-0123456789abcdef";

fn config() -> Config {
    let mut config = Config::default();
    config.providers.insert(
        "bubna".to_string(),
        ProviderConfig {
            api_key: Some(format!("  {KEY}  ")),
            // Always set under `cargo test`, and long enough to count.
            api_key_env: Some("CARGO_MANIFEST_DIR".to_string()),
            headers: BTreeMap::from([
                ("X-Api-Key".to_string(), "hdr-secret-value-42".to_string()),
                ("Accept".to_string(), "application/json".to_string()),
            ]),
            ..ProviderConfig::default()
        },
    );
    config.mcp.servers.insert(
        "github".to_string(),
        McpServerConfig {
            headers: BTreeMap::from([(
                "Authorization".to_string(),
                "Bearer ghp-test-bearer-token".to_string(),
            )]),
            env: BTreeMap::from([
                ("GITHUB_TOKEN".to_string(), "ghp-test-env-token".to_string()),
                ("NODE_ENV".to_string(), "production".to_string()),
                ("SHORT_TOKEN".to_string(), "abc".to_string()),
            ]),
            ..McpServerConfig::default()
        },
    );
    config
}

fn auth(dir: &std::path::Path) -> AuthStore {
    let mut auth = AuthStore::new_empty(dir.join("auth.json"));
    auth.upsert(
        "openai",
        Account {
            label: "me".to_string(),
            kind: "oauth".to_string(),
            access: "oauth-access-test-token".to_string(),
            refresh: Some("oauth-refresh-test-token".to_string()),
            expires_at: None,
            email: None,
            extra: Default::default(),
        },
    );
    auth
}

#[test]
fn every_secret_the_daemon_holds_is_in_the_set() {
    let dir = tempfile::tempdir().unwrap();
    let secrets = secret_set(&config(), &auth(dir.path()));
    let text = format!(
        "{KEY} {env} hdr-secret-value-42 oauth-access-test-token oauth-refresh-test-token \
         Bearer ghp-test-bearer-token ghp-test-env-token",
        env = env!("CARGO_MANIFEST_DIR"),
    );
    assert_eq!(
        secrets.redact(&text),
        "[redacted: bubna api key] [redacted: bubna api key] \
         [redacted: bubna X-Api-Key header] [redacted: openai access token] \
         [redacted: openai refresh token] [redacted: mcp github Authorization header] \
         [redacted: mcp github GITHUB_TOKEN]"
    );
}

#[test]
fn values_not_named_secret_or_too_short_stay() {
    let dir = tempfile::tempdir().unwrap();
    let secrets = secret_set(&config(), &auth(dir.path()));
    let text = "Accept: application/json, NODE_ENV=production, SHORT_TOKEN=abc";
    assert_eq!(secrets.redact(text), text);
}

#[test]
fn tool_output_and_error_messages_are_redacted() {
    let dir = tempfile::tempdir().unwrap();
    let secrets = secret_set(&config(), &auth(dir.path()));
    let output = ToolOutput::text(format!("api_key = \"{KEY}\""))
        .with_preview(KEY)
        .with_title("Bash cat providers.toml");
    let Ok(output) = redact_tool_result(&secrets, Ok(output)) else {
        panic!("an output stays an output");
    };
    assert_eq!(output.content, "api_key = \"[redacted: bubna api key]\"");
    assert_eq!(output.preview, "[redacted: bubna api key]");
    assert_eq!(output.title, "Bash cat providers.toml");

    let failed = redact_tool_result(&secrets, Err(ToolError::failed(format!("bad key {KEY}"))));
    assert!(
        matches!(&failed, Err(ToolError::Failed(m)) if m == "bad key [redacted: bubna api key]"),
        "{failed:?}"
    );
    let io = redact_tool_result(
        &secrets,
        Err(ToolError::Io(std::io::Error::other(format!("open {KEY}")))),
    );
    assert!(
        matches!(&io, Err(ToolError::Failed(m)) if m == "io: open [redacted: bubna api key]"),
        "{io:?}"
    );
}

#[test]
fn an_input_quoting_a_label_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let secrets = secret_set(&config(), &auth(dir.path()));
    let write = serde_json::json!({
        "path": "providers.toml",
        "content": "[providers.bubna]\napi_key = \"[redacted: bubna api key]\"\n",
    });
    let refused = refuse_labelled_input(&secrets, &write);
    assert!(
        matches!(&refused, Err(ToolError::InvalidInput(m)) if m.starts_with("[redacted: bubna api key] stands in")),
        "{refused:?}"
    );
    let nested =
        serde_json::json!({ "ops": [{ "args": { "command": "echo [redacted: bubna api key]" } }] });
    assert!(refuse_labelled_input(&secrets, &nested).is_err());
    let plain = serde_json::json!({ "command": "cat Cargo.toml", "timeout_secs": 5 });
    assert!(refuse_labelled_input(&secrets, &plain).is_ok());
}
