use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use pled_harness_plugin::sink::UiSink;
use pled_harness_plugin::types::{CommandOutcome, HookEvent, HookResult, PluginManifest};
use pled_harness_plugin::{LuaPlugin, PluginError, PluginRuntime};
use serde_json::json;

#[derive(Default, Clone)]
struct TestUiSink {
    toasts: Arc<std::sync::Mutex<Vec<String>>>,
    statuses: Arc<std::sync::Mutex<Vec<String>>>,
}

impl UiSink for TestUiSink {
    fn toast(&self, text: &str) {
        self.toasts.lock().unwrap().push(text.to_string());
    }

    fn status(&self, text: &str) {
        self.statuses.lock().unwrap().push(text.to_string());
    }
}

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("echo-lua")
}

#[tokio::test]
async fn test_lua_plugin_load_and_definitions() {
    let sink = Arc::new(TestUiSink::default());
    let fix = fixture_path();
    let manifest_str = std::fs::read_to_string(fix.join("plugin.toml")).unwrap();
    let manifest: PluginManifest = toml::from_str(&manifest_str).unwrap();

    let plugin = LuaPlugin::load(&manifest, &fix.join("main.lua"), 32, 2000, sink).unwrap();

    assert_eq!(plugin.name(), "echo-lua");
    assert_eq!(plugin.version(), "0.1.0");

    let tools = plugin.tools();
    assert_eq!(tools.len(), 3);
    assert!(tools.iter().any(|t| t.name == "echo_tool"));
    assert!(tools.iter().any(|t| t.name == "allocate_mem"));
    assert!(tools.iter().any(|t| t.name == "infinite_loop"));

    let commands = plugin.commands();
    assert_eq!(commands.len(), 3);
    assert!(commands.iter().any(|c| c.name == "echo_cmd"));
    assert!(commands.iter().any(|c| c.name == "prompt_cmd"));
    assert!(commands.iter().any(|c| c.name == "toast_cmd"));
}

#[tokio::test]
async fn test_lua_plugin_tool_call() {
    let sink = Arc::new(TestUiSink::default());
    let fix = fixture_path();
    let manifest_str = std::fs::read_to_string(fix.join("plugin.toml")).unwrap();
    let manifest: PluginManifest = toml::from_str(&manifest_str).unwrap();

    let plugin = LuaPlugin::load(&manifest, &fix.join("main.lua"), 32, 2000, sink.clone()).unwrap();

    let input = json!({ "msg": "hello world", "trigger_toast": true });
    let res = plugin.call_tool("echo_tool", input.clone()).await.unwrap();
    assert_eq!(res["msg"], "hello world");

    let toasts = sink.toasts.lock().unwrap().clone();
    assert_eq!(toasts, vec!["hello from echo_tool"]);
    let statuses = sink.statuses.lock().unwrap().clone();
    assert_eq!(statuses, vec!["running echo_tool"]);
}

#[tokio::test]
async fn test_lua_plugin_commands() {
    let sink = Arc::new(TestUiSink::default());
    let fix = fixture_path();
    let manifest_str = std::fs::read_to_string(fix.join("plugin.toml")).unwrap();
    let manifest: PluginManifest = toml::from_str(&manifest_str).unwrap();

    let plugin = LuaPlugin::load(&manifest, &fix.join("main.lua"), 32, 2000, sink.clone()).unwrap();

    let out1 = plugin
        .run_command("echo_cmd", "foo".to_string())
        .await
        .unwrap();
    assert_eq!(
        out1,
        CommandOutcome::InsertText("inserted: foo".to_string())
    );

    let out2 = plugin
        .run_command("prompt_cmd", "bar".to_string())
        .await
        .unwrap();
    assert_eq!(out2, CommandOutcome::SendPrompt("sent: bar".to_string()));

    let out3 = plugin
        .run_command("toast_cmd", "baz".to_string())
        .await
        .unwrap();
    assert_eq!(out3, CommandOutcome::Nothing);

    let toasts = sink.toasts.lock().unwrap().clone();
    assert_eq!(toasts, vec!["toast: baz"]);
}

#[tokio::test]
async fn test_lua_plugin_pre_tool_call_deny_and_modify() {
    let sink = Arc::new(TestUiSink::default());
    let fix = fixture_path();
    let manifest_str = std::fs::read_to_string(fix.join("plugin.toml")).unwrap();
    let manifest: PluginManifest = toml::from_str(&manifest_str).unwrap();

    let plugin = LuaPlugin::load(&manifest, &fix.join("main.lua"), 32, 2000, sink.clone()).unwrap();

    // 1. Normal continue
    let normal_event = HookEvent::pre_tool_call(
        "test_tool".to_string(),
        json!({ "msg": "ok" }),
        PathBuf::from("/work"),
    );
    let res1 = plugin.hook(normal_event).await.unwrap();
    assert_eq!(res1, HookResult::Continue);

    // 2. Deny
    let deny_event = HookEvent::pre_tool_call(
        "test_tool".to_string(),
        json!({ "deny": true }),
        PathBuf::from("/work"),
    );
    let res2 = plugin.hook(deny_event).await.unwrap();
    assert_eq!(
        res2,
        HookResult::Deny {
            reason: "denied by pre_tool_call hook".to_string()
        }
    );

    // 3. Modify
    let modify_event = HookEvent::pre_tool_call(
        "test_tool".to_string(),
        json!({ "modify": true, "key": "val" }),
        PathBuf::from("/work"),
    );
    let res3 = plugin.hook(modify_event).await.unwrap();
    match res3 {
        HookResult::ModifyInput(new_input) => {
            assert_eq!(new_input["modified"], true);
            assert_eq!(new_input["injected"], "extra_field");
        }
        _ => panic!("expected ModifyInput"),
    }

    let work = std::env::temp_dir().join("work");
    // 4. A guard on the files the call names, whatever the argument shape.
    let guarded = HookEvent::pre_tool_call(
        "multi_edit".to_string(),
        json!({ "files": [{ "path": "a.txt", "ops": [] }, { "path": "secret/guarded.txt", "ops": [] }] }),
        work.clone(),
    );
    let guarded_path = work.join("secret").join("guarded.txt");
    assert_eq!(
        plugin.hook(guarded).await.unwrap(),
        HookResult::Deny {
            reason: format!("guarded path {}", guarded_path.display())
        }
    );

    // 5. Toast via hook
    let toast_event = HookEvent::pre_tool_call(
        "test_tool".to_string(),
        json!({ "toast_pre": true }),
        PathBuf::from("/work"),
    );
    let _ = plugin.hook(toast_event).await.unwrap();
    let toasts = sink.toasts.lock().unwrap().clone();
    assert_eq!(toasts, vec!["toast from pre_tool_call"]);
}

#[tokio::test]
async fn test_lua_plugin_memory_limit_error() {
    let sink = Arc::new(TestUiSink::default());
    let fix = fixture_path();
    let manifest_str = std::fs::read_to_string(fix.join("plugin.toml")).unwrap();
    let manifest: PluginManifest = toml::from_str(&manifest_str).unwrap();

    // Set memory limit to a small 2 MB
    let plugin = LuaPlugin::load(&manifest, &fix.join("main.lua"), 2, 2000, sink).unwrap();

    let res = plugin.call_tool("allocate_mem", json!({})).await;
    assert!(res.is_err());
    match res.unwrap_err() {
        PluginError::MemoryLimit(msg) => {
            assert!(msg.contains("memory"), "expected memory in message: {msg}");
        }
        err => panic!("expected MemoryLimit error, got {err:?}"),
    }
}

#[tokio::test]
async fn test_lua_plugin_timeout_via_infinite_loop() {
    let sink = Arc::new(TestUiSink::default());
    let fix = fixture_path();
    let manifest_str = std::fs::read_to_string(fix.join("plugin.toml")).unwrap();
    let manifest: PluginManifest = toml::from_str(&manifest_str).unwrap();

    // Short timeout of 100ms
    let plugin = LuaPlugin::load(&manifest, &fix.join("main.lua"), 32, 100, sink).unwrap();

    let start = std::time::Instant::now();
    let res = plugin.call_tool("infinite_loop", json!({})).await;
    let elapsed = start.elapsed();

    assert!(res.is_err());
    match res.unwrap_err() {
        PluginError::Timeout => {}
        err => panic!("expected Timeout error, got {err:?}"),
    }
    assert!(
        elapsed < Duration::from_secs(2),
        "timeout should trigger quickly, elapsed: {elapsed:?}"
    );
}

#[tokio::test]
async fn test_lua_sandbox_blocks_unsafe_globals_and_bytecode() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("main.lua");
    std::fs::write(
        &script,
        r#"
        return {
            tools = {
                {
                    name = "probe",
                    description = "Probes disabled globals",
                    schema = {},
                    handler = function(_)
                        return {
                            io = io ~= nil,
                            os = os ~= nil,
                            package = package ~= nil,
                            debug = debug ~= nil,
                            require = require ~= nil,
                            load = load ~= nil,
                            loadfile = loadfile ~= nil,
                            dofile = dofile ~= nil,
                            collectgarbage = collectgarbage ~= nil,
                            string_dump = string.dump ~= nil,
                            safe_math = math.abs(-3) == 3,
                            safe_utf8 = utf8.len("hi") == 2,
                        }
                    end
                }
            }
        }
        "#,
    )
    .unwrap();
    let manifest: PluginManifest = toml::from_str(
        r#"
        name = "sandbox-probe"
        version = "0.1.0"
        kind = "lua"
        "#,
    )
    .unwrap();

    let plugin = LuaPlugin::load(
        &manifest,
        &script,
        32,
        2000,
        Arc::new(TestUiSink::default()),
    )
    .unwrap();
    let res = plugin.call_tool("probe", json!({})).await.unwrap();
    assert_eq!(res["io"], false);
    assert_eq!(res["os"], false);
    assert_eq!(res["package"], false);
    assert_eq!(res["debug"], false);
    assert_eq!(res["require"], false);
    assert_eq!(res["load"], false);
    assert_eq!(res["loadfile"], false);
    assert_eq!(res["dofile"], false);
    assert_eq!(res["collectgarbage"], false);
    assert_eq!(res["string_dump"], false);
    assert_eq!(res["safe_math"], true);
    assert_eq!(res["safe_utf8"], true);

    let bytecode = dir.path().join("bytecode.lua");
    std::fs::write(&bytecode, b"\x1bLuaT\x00\x19\x93\r\n\x1a\n").unwrap();
    let bc_res = LuaPlugin::load(
        &manifest,
        &bytecode,
        32,
        2000,
        Arc::new(TestUiSink::default()),
    );
    assert!(bc_res.is_err(), "bytecode chunks must be rejected");
}

#[tokio::test]
async fn test_lua_initial_load_infinite_loop_times_out() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("main.lua");
    std::fs::write(&script, "while true do end\nreturn {}").unwrap();
    let manifest: PluginManifest = toml::from_str(
        r#"
        name = "hang-on-load"
        version = "0.1.0"
        kind = "lua"
        "#,
    )
    .unwrap();

    let start = std::time::Instant::now();
    let res = LuaPlugin::load(&manifest, &script, 32, 100, Arc::new(TestUiSink::default()));
    let elapsed = start.elapsed();

    assert!(matches!(res, Err(PluginError::Timeout)));
    assert!(elapsed < Duration::from_secs(2), "elapsed: {elapsed:?}");
}

#[tokio::test]
async fn test_lua_pre_tool_call_receives_targets_cwd() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("main.lua");
    std::fs::write(
        &script,
        r#"
        return {
            hooks = {
                pre_tool_call = function(name, input, targets)
                    if not targets or targets.cwd == nil then
                        return { deny = "missing cwd" }
                    end
                    return {
                        modify_input = {
                            seen_cwd = targets.cwd,
                            seen_paths = targets.paths,
                            seen_globs = targets.globs,
                            pled_cwd = pled.cwd(),
                        }
                    }
                end
            }
        }
        "#,
    )
    .unwrap();
    let manifest: PluginManifest = toml::from_str(
        r#"
        name = "cwd-hook"
        version = "0.1.0"
        kind = "lua"
        "#,
    )
    .unwrap();

    let plugin = LuaPlugin::load(
        &manifest,
        &script,
        32,
        2000,
        Arc::new(TestUiSink::default()),
    )
    .unwrap();
    let cwd = std::env::temp_dir().join("pled-cwd-test");
    let event = HookEvent::pre_tool_call("edit", json!({ "path": "a.rs" }), cwd.clone());
    let res = plugin.hook(event).await.unwrap();
    match res {
        HookResult::ModifyInput(val) => {
            assert_eq!(val["seen_cwd"], cwd.to_string_lossy().as_ref());
            assert_eq!(val["pled_cwd"], cwd.to_string_lossy().as_ref());
            assert_eq!(
                val["seen_paths"][0],
                cwd.join("a.rs").to_string_lossy().as_ref()
            );
            assert!(val["seen_globs"].is_array());
        }
        other => panic!("expected ModifyInput, got {other:?}"),
    }
}

#[tokio::test]
async fn test_lua_plugin_records_effects_and_backwards_compat_manifest() {
    let sink = Arc::new(TestUiSink::default());
    let fix = fixture_path();
    let manifest_str = std::fs::read_to_string(fix.join("plugin.toml")).unwrap();
    let manifest: PluginManifest = toml::from_str(&manifest_str).unwrap();
    assert!(!manifest.permissions.allows_any_privileged());

    let plugin = LuaPlugin::load(&manifest, &fix.join("main.lua"), 32, 2000, sink).unwrap();
    let _ = plugin
        .call_tool("echo_tool", json!({ "trigger_toast": true }))
        .await
        .unwrap();

    let effects = plugin.drain_effects();
    assert_eq!(effects.len(), 2);
}

#[tokio::test]
async fn test_lua_hook_table_shapes_do_not_clobber_input_to_null() {
    let cases = vec![
        ("return { continue = true }", HookResult::Continue),
        (
            r#"return { continue = false, reason = "no" }"#,
            HookResult::Deny {
                reason: "no".to_string(),
            },
        ),
        (r#"return { type = "continue" }"#, HookResult::Continue),
        (
            r#"return { type = "deny", reason = "nope" }"#,
            HookResult::Deny {
                reason: "nope".to_string(),
            },
        ),
        (
            r#"return { type = "modify_input", input = { k = 1 } }"#,
            HookResult::ModifyInput(json!({ "k": 1 })),
        ),
        (
            r#"return { deny = { reason = "tbl" } }"#,
            HookResult::Deny {
                reason: "tbl".to_string(),
            },
        ),
        (r#"return { deny = false }"#, HookResult::Continue),
        (
            r#"return { deny = true, reason = "bool_deny" }"#,
            HookResult::Deny {
                reason: "bool_deny".to_string(),
            },
        ),
        (r#"return { action = "allow" }"#, HookResult::Continue),
        (
            r#"return { action = "deny", reason = "act" }"#,
            HookResult::Deny {
                reason: "act".to_string(),
            },
        ),
        ("return {}", HookResult::Continue),
        (r#"return "CONTINUE""#, HookResult::Continue),
    ];

    for (ret_stmt, expected) in cases {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("main.lua");
        std::fs::write(
            &script,
            format!("return {{ hooks = {{ pre_tool_call = function(n, i) {ret_stmt} end }} }}"),
        )
        .unwrap();
        let manifest: PluginManifest = toml::from_str(
            r#"
            name = "shape-test"
            version = "0.1.0"
            kind = "lua"
            "#,
        )
        .unwrap();
        let plugin = LuaPlugin::load(
            &manifest,
            &script,
            32,
            2000,
            Arc::new(TestUiSink::default()),
        )
        .unwrap();
        let res = plugin
            .hook(HookEvent::pre_tool_call(
                "edit",
                json!({ "path": "a.rs" }),
                dir.path().to_path_buf(),
            ))
            .await
            .unwrap();
        assert_eq!(res, expected, "for return statement: {ret_stmt}");
    }
}
