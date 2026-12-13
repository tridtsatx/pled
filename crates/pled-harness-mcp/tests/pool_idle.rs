//! How the pool reaps idle servers: real stdio servers (the fake MCP helper binary) that start,
//! sit idle and are collected, or are kept because a call is in flight.

mod support;

use std::collections::BTreeMap;
use std::time::Duration;

use pled_harness_mcp::McpPool;
use support::fake_config;

fn fake_mcp_config() -> pled_harness_types::McpServerConfig {
    fake_config(true, 10)
}

fn off_launch() -> std::sync::Arc<pled_harness_sandbox::SandboxLaunch> {
    let policy = pled_harness_types::SandboxPolicy::off(std::env::temp_dir(), std::env::temp_dir());
    std::sync::Arc::new(pled_harness_sandbox::SandboxLaunch::new(
        std::sync::Arc::new(policy),
        None,
    ))
}

async fn wait_for_file(path: &std::path::Path) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while !std::fs::metadata(path).is_ok_and(|meta| meta.len() > 0) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("fixture did not reach synchronization point");
}

#[cfg(target_os = "linux")]
async fn wait_for_exit(pid: &str) {
    let path = format!("/proc/{pid}");
    tokio::time::timeout(Duration::from_secs(5), async {
        while std::path::Path::new(&path).exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("old server process is still alive");
}

#[tokio::test]
async fn reload_before_and_after_start_replaces_only_the_old_stdio_client() {
    let mut servers = BTreeMap::new();
    servers.insert("test-srv".to_string(), fake_mcp_config());
    let pool = McpPool::new(servers, None, None);
    pool.set_sandbox(Some(off_launch())).await;
    let old = pool.get_or_start_client("test-srv").await.unwrap();
    pool.set_sandbox(Some(off_launch())).await;
    assert!(std::sync::Arc::ptr_eq(
        &old,
        &pool.get_or_start_client("test-srv").await.unwrap()
    ));
    pool.set_sandbox(None).await;
    assert!(!old.is_alive());
    let new = pool.get_or_start_client("test-srv").await.unwrap();
    assert!(!std::sync::Arc::ptr_eq(&old, &new));
    pool.shutdown().await;
}

#[tokio::test]
async fn reload_during_handshake_never_publishes_the_old_process() {
    let dir = tempfile::tempdir().unwrap();
    let gate = dir.path().join("gate");
    let ready = dir.path().join("gate.ready");
    let pidfile = dir.path().join("pid");
    let mut cfg = fake_mcp_config();
    cfg.env.insert(
        "FAKE_MCP_HANDSHAKE_GATE".into(),
        gate.to_string_lossy().into_owned(),
    );
    cfg.env.insert(
        "FAKE_MCP_PIDFILE".into(),
        pidfile.to_string_lossy().into_owned(),
    );
    let pool = McpPool::new(BTreeMap::from([("test-srv".into(), cfg)]), None, None);
    let task = tokio::spawn({
        let pool = pool.clone();
        async move { pool.get_or_start_client("test-srv").await }
    });
    wait_for_file(&ready).await;
    let _pid = std::fs::read_to_string(&pidfile).unwrap();
    pool.set_sandbox(Some(off_launch())).await;
    std::fs::write(&gate, "go").unwrap();
    assert!(task.await.unwrap().is_err());
    #[cfg(target_os = "linux")]
    wait_for_exit(&_pid).await;
    let client = pool.get_or_start_client("test-srv").await.unwrap();
    assert!(client.is_alive());
    pool.shutdown().await;
}

#[tokio::test]
async fn reload_during_call_does_not_repeat_side_effect_and_kills_process() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("pid");
    let counter = dir.path().join("counter");
    let mut cfg = fake_mcp_config();
    cfg.env.insert(
        "FAKE_MCP_PIDFILE".into(),
        pidfile.to_string_lossy().into_owned(),
    );
    let pool = McpPool::new(BTreeMap::from([("test-srv".into(), cfg)]), None, None);
    let _client = pool.get_or_start_client("test-srv").await.unwrap();
    let _pid = std::fs::read_to_string(&pidfile).unwrap();
    let task = tokio::spawn({
        let pool = pool.clone();
        let counter = counter.clone();
        async move {
            pool.call(
                "test-srv",
                "count_and_wait",
                serde_json::json!({"counter": counter}),
            )
            .await
        }
    });
    wait_for_file(&counter).await;
    pool.set_sandbox(Some(off_launch())).await;
    assert!(
        tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap()
            .is_err()
    );
    assert_eq!(std::fs::read_to_string(counter).unwrap(), "1");
    #[cfg(target_os = "linux")]
    wait_for_exit(&_pid).await;
    pool.shutdown().await;
}

#[tokio::test]
async fn test_idle_client_reaped_at_next_pool_access() {
    let mut servers = BTreeMap::new();
    servers.insert("test-srv".to_string(), fake_mcp_config());
    let pool = McpPool::new(servers, None, None);
    pool.set_idle_timeout(Duration::from_millis(50));

    // Discover tools so the schema is cached in memory
    let tools = pool.list_tools("test-srv").await.unwrap();
    assert!(!tools.is_empty());
    assert!(pool.is_running_async("test-srv").await);

    // Wait past threshold
    tokio::time::sleep(Duration::from_millis(80)).await;

    // Next pool access should reap the expired client and serve tools from cache
    let all_tools = pool.list_all_tools().await;
    assert!(!all_tools.is_empty());
    assert!(!pool.is_running_async("test-srv").await);

    // Starting again works (returns to lazy state)
    let _client2 = pool.get_or_start_client("test-srv").await.unwrap();
    assert!(pool.is_running_async("test-srv").await);
}

#[tokio::test]
async fn test_idle_client_reaped_via_statuses() {
    let mut servers = BTreeMap::new();
    servers.insert("test-srv".to_string(), fake_mcp_config());
    let pool = McpPool::new(servers, None, None);
    pool.set_idle_timeout(Duration::from_millis(50));

    let _tools = pool.list_tools("test-srv").await.unwrap();
    assert!(pool.is_running_async("test-srv").await);

    tokio::time::sleep(Duration::from_millis(80)).await;

    // calling statuses() triggers reap
    let _statuses = pool.statuses();
    assert!(!pool.is_running_async("test-srv").await);
}

#[tokio::test]
async fn test_client_inside_threshold_not_reaped() {
    let mut servers = BTreeMap::new();
    servers.insert("test-srv".to_string(), fake_mcp_config());
    let pool = McpPool::new(servers, None, None);
    pool.set_idle_timeout(Duration::from_secs(60));

    let _client = pool.get_or_start_client("test-srv").await.unwrap();
    assert!(pool.is_running_async("test-srv").await);

    // Access pool; client is well within 60s threshold
    let _tools = pool.list_all_tools().await;
    assert!(pool.is_running_async("test-srv").await);
}

#[tokio::test]
async fn test_call_in_flight_never_reaped() {
    let mut servers = BTreeMap::new();
    servers.insert("test-srv".to_string(), fake_mcp_config());
    let pool = McpPool::new(servers, None, None);
    pool.set_idle_timeout(Duration::from_millis(30));

    // Acquire client with in-flight guard
    let (_client, guard) = pool.acquire_client("test-srv").await.unwrap();
    assert!(pool.is_running_async("test-srv").await);

    // Sleep past the 30ms idle threshold while call is in flight
    tokio::time::sleep(Duration::from_millis(60)).await;

    // Pool access must NOT reap in-flight call
    let reaped = pool.reap_idle().await;
    assert!(reaped.is_empty());
    assert!(pool.is_running_async("test-srv").await);

    // Drop in-flight guard
    drop(guard);

    // Sleep past threshold again
    tokio::time::sleep(Duration::from_millis(50)).await;

    // Now it should be reaped on next pool access
    let reaped = pool.reap_idle().await;
    assert_eq!(reaped, vec!["test-srv".to_string()]);
    assert!(!pool.is_running_async("test-srv").await);
}

#[tokio::test]
async fn test_zero_threshold_disables_reaping() {
    let mut servers = BTreeMap::new();
    servers.insert("test-srv".to_string(), fake_mcp_config());
    let pool = McpPool::new(servers, None, None);
    pool.set_idle_timeout_secs(0);

    let _client = pool.get_or_start_client("test-srv").await.unwrap();
    assert!(pool.is_running_async("test-srv").await);

    // Wait and access pool
    tokio::time::sleep(Duration::from_millis(60)).await;
    let _tools = pool.list_all_tools().await;

    // Threshold 0 disables reaping
    assert!(pool.is_running_async("test-srv").await);
    let reaped = pool.reap_idle().await;
    assert!(reaped.is_empty());
    assert!(pool.is_running_async("test-srv").await);
}
