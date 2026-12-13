use std::collections::BTreeMap;

use pled_harness_mcp::{McpPool, McpToolInfo};
use pled_harness_types::{McpCliOp, McpCliReply, McpMode, McpServerConfig};
use serde_json::json;

mod support;

/// The cross-platform fake server (`pled-fake-mcp`) in cli mode.
fn fake(mode: Option<McpMode>, description: Option<&str>) -> McpServerConfig {
    McpServerConfig {
        mode,
        description: description.map(str::to_string),
        ..support::fake_config(true, 10)
    }
}

fn pool_of(servers: Vec<(&str, McpServerConfig)>) -> std::sync::Arc<McpPool> {
    McpPool::new(
        servers
            .into_iter()
            .map(|(name, cfg)| (name.to_string(), cfg))
            .collect::<BTreeMap<_, _>>(),
        None,
        None,
    )
}

fn echo_tool_only(server: &str) -> Vec<(String, McpToolInfo)> {
    vec![(
        server.to_string(),
        McpToolInfo {
            name: "t".into(),
            description: "d".into(),
            input_schema: json!({"type": "object"}),
        },
    )]
}

#[test]
fn native_tools_drop_servers_whose_mode_is_cli() {
    let pool = pool_of(vec![
        ("native", fake(Some(McpMode::Tools), None)),
        ("viacli", fake(Some(McpMode::Cli), None)),
        ("auto", fake(None, None)),
    ]);
    let mut all = echo_tool_only("native");
    all.extend(echo_tool_only("viacli"));
    all.extend(echo_tool_only("auto"));
    let kept: Vec<String> = pool.native_tools(all).into_iter().map(|(s, _)| s).collect();
    assert_eq!(kept, ["native", "auto"]);
}

#[test]
fn auto_uses_the_threshold_setting_per_server() {
    let pool = pool_of(vec![("auto", fake(None, None))]);
    let heavy = vec![(
        "auto".to_string(),
        McpToolInfo {
            name: "t".into(),
            description: "x".repeat(400),
            input_schema: json!({"type": "object"}),
        },
    )];
    // ~100+ tokens: native under the 2000 default, cli with a threshold of 50.
    assert_eq!(pool.native_tools(heavy.clone()).len(), 1);
    pool.set_cli_policy(McpMode::Auto, 50);
    assert!(pool.native_tools(heavy.clone()).is_empty());
    // A pool-wide default of cli applies to a server that sets none...
    pool.set_cli_policy(McpMode::Cli, 2000);
    assert!(pool.native_tools(echo_tool_only("auto")).is_empty());
    // ...and the server's own mode beats it.
    let pinned = pool_of(vec![("auto", fake(Some(McpMode::Tools), None))]);
    pinned.set_cli_policy(McpMode::Cli, 0);
    assert_eq!(pinned.native_tools(heavy).len(), 1);
}

#[test]
fn auto_keeps_ten_servers_of_1900_tokens_each_native() {
    let names: Vec<_> = (0..10).map(|i| format!("srv{i}")).collect();
    let pool = pool_of(
        names
            .iter()
            .map(|s| (s.as_str(), fake(None, None)))
            .collect(),
    );
    let tool = McpToolInfo {
        name: "t".into(),
        description: "x".repeat(7597),
        input_schema: json!({}),
    };
    assert_eq!(
        pled_harness_mcp::mode::schema_tokens(std::slice::from_ref(&tool)),
        1900
    );
    let all = names.iter().map(|s| (s.clone(), tool.clone())).collect();
    let kept: Vec<_> = pool.native_tools(all).into_iter().map(|(s, _)| s).collect();
    assert_eq!(kept, names);
}

#[tokio::test]
async fn the_index_lists_cli_servers_from_the_cache_only() {
    let pool = pool_of(vec![
        ("viacli", fake(Some(McpMode::Cli), Some("Fake things."))),
        ("native", fake(Some(McpMode::Tools), None)),
        (
            "off",
            McpServerConfig {
                enabled: false,
                ..fake(Some(McpMode::Cli), None)
            },
        ),
    ]);
    // Nothing listed yet: only the explicit cli server shows, without a count.
    let index = pool.cli_servers_cached();
    assert_eq!(index.len(), 1);
    assert_eq!(index[0].name, "viacli");
    assert_eq!(index[0].tools, None);
    assert_eq!(index[0].description, "Fake things.");
    // Listed once: the count and, without a configured description, the tool names.
    pool.list_tools("viacli").await.expect("list");
    let index = pool.cli_servers_cached();
    assert_eq!(index[0].tools, Some(3));
    let pool2 = pool_of(vec![("viacli", fake(Some(McpMode::Cli), None))]);
    pool2.list_tools("viacli").await.expect("list");
    assert_eq!(
        pool2.cli_servers_cached()[0].description,
        "tools: echo, fail, slow"
    );
}

async fn run(pool: &McpPool, op: McpCliOp, dir: &std::path::Path, cap: usize) -> McpCliReply {
    pool.run_cli(&op, dir.to_path_buf(), cap).await
}

#[tokio::test]
async fn list_and_describe_read_the_pools_schemas() {
    let tmp = tempfile::tempdir().unwrap();
    let pool = pool_of(vec![(
        "fake",
        fake(Some(McpMode::Cli), Some("Fake server.")),
    )]);
    let list = run(&pool, McpCliOp::List, tmp.path(), 1000).await;
    assert_eq!(
        list.text,
        "fake (tools not loaded, via pled mcp): Fake server.\n"
    );

    let server = run(
        &pool,
        McpCliOp::Describe {
            server: "fake".into(),
            tool: None,
        },
        tmp.path(),
        1000,
    )
    .await;
    assert!(!server.is_error, "{}", server.text);
    assert!(
        server.text.starts_with("fake: 3 tools\n"),
        "{}",
        server.text
    );
    assert!(
        server.text.contains("- echo: Echoes arguments\n"),
        "{}",
        server.text
    );

    let tool = run(
        &pool,
        McpCliOp::Describe {
            server: "fake".into(),
            tool: Some("echo".into()),
        },
        tmp.path(),
        1000,
    )
    .await;
    assert!(
        tool.text.contains("text (string, optional)"),
        "{}",
        tool.text
    );

    let missing = run(
        &pool,
        McpCliOp::Describe {
            server: "fake".into(),
            tool: Some("nope".into()),
        },
        tmp.path(),
        1000,
    )
    .await;
    assert!(missing.is_error);
    assert!(
        missing.text.contains("no tool 'nope'") && missing.text.contains("echo"),
        "{}",
        missing.text
    );

    let unknown = run(
        &pool,
        McpCliOp::Describe {
            server: "ghost".into(),
            tool: None,
        },
        tmp.path(),
        1000,
    )
    .await;
    assert!(
        unknown.is_error && unknown.text.contains("not configured"),
        "{}",
        unknown.text
    );
}

#[tokio::test]
async fn a_call_prints_text_and_writes_images_and_resources_to_files() {
    let tmp = tempfile::tempdir().unwrap();
    let pool = pool_of(vec![("fake", fake(Some(McpMode::Cli), None))]);
    let reply = run(
        &pool,
        McpCliOp::Call {
            server: "fake".into(),
            tool: "echo".into(),
            args: json!({"text": "hi", "_media": true}),
        },
        tmp.path(),
        10_000,
    )
    .await;
    assert!(!reply.is_error, "{}", reply.text);
    assert!(reply.text.contains("\"text\": \"hi\""), "{}", reply.text);
    let saved: Vec<&str> = reply
        .text
        .lines()
        .filter(|l| l.starts_with("[saved "))
        .collect();
    assert_eq!(saved.len(), 2, "{}", reply.text);
    assert!(
        saved[0].contains("image image/png, 9 bytes"),
        "{}",
        saved[0]
    );
    let path = saved[0].rsplit(": ").next().unwrap().trim_end_matches(']');
    assert!(path.starts_with(tmp.path().to_str().unwrap()), "{path}");
    assert_eq!(std::fs::read(path).unwrap(), b"imagedata");
    assert!(saved[1].contains("resource text/plain"), "{}", saved[1]);
}

#[tokio::test]
async fn a_tool_error_is_an_error_reply() {
    let tmp = tempfile::tempdir().unwrap();
    let pool = pool_of(vec![("fake", fake(Some(McpMode::Cli), None))]);
    let reply = run(
        &pool,
        McpCliOp::Call {
            server: "fake".into(),
            tool: "fail".into(),
            args: json!({}),
        },
        tmp.path(),
        1000,
    )
    .await;
    assert!(reply.is_error);
    assert_eq!(reply.text, "failed intentionally");

    let bad = run(
        &pool,
        McpCliOp::Call {
            server: "fake".into(),
            tool: "echo".into(),
            args: json!([1]),
        },
        tmp.path(),
        1000,
    )
    .await;
    assert!(
        bad.is_error && bad.text.contains("JSON object"),
        "{}",
        bad.text
    );
}

#[tokio::test]
async fn a_long_text_is_cut_and_saved_whole() {
    let tmp = tempfile::tempdir().unwrap();
    let pool = pool_of(vec![("fake", fake(Some(McpMode::Cli), None))]);
    let reply = run(
        &pool,
        McpCliOp::Call {
            server: "fake".into(),
            tool: "echo".into(),
            args: json!({"_big": 5000}),
        },
        tmp.path(),
        200,
    )
    .await;
    assert!(!reply.is_error);
    assert!(
        reply.text.contains("characters truncated"),
        "{}",
        reply.text
    );
    let note = reply
        .text
        .lines()
        .find(|l| l.starts_with("[output cut at 200"))
        .expect("note");
    let path = note
        .rsplit("full text: ")
        .next()
        .unwrap()
        .trim_end_matches(']');
    assert_eq!(std::fs::read_to_string(path).unwrap().len(), 5000);
}

#[tokio::test]
async fn a_pool_with_an_off_sandbox_policy_still_starts_its_servers() {
    // `off` returns the command unchanged: the typed launch parameter reaches the
    // spawn without altering it. (An enforced policy needs the host's bwrap, so
    // its wrapping is covered by pled-harness-sandbox's own tests.)
    let pool = pool_of(vec![("fake", fake(None, None))]);
    let policy = pled_harness_types::SandboxPolicy::off(
        std::path::PathBuf::from("/w"),
        std::path::PathBuf::from("/t"),
    );
    pool.set_sandbox(Some(std::sync::Arc::new(
        pled_harness_sandbox::SandboxLaunch::new(std::sync::Arc::new(policy), None),
    )))
    .await;
    assert_eq!(pool.list_tools("fake").await.expect("list").len(), 3);
    pool.set_sandbox(None).await;
}
