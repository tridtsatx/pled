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
