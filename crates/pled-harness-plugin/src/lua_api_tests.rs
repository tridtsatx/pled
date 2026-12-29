use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
#[cfg(unix)]
use std::time::Duration;

use serde_json::json;

use super::*;
use crate::lua_sandbox::{create_sandboxed_lua, map_lua_error};
use crate::sink::UiSink;
use crate::types::PluginPermissions;

#[derive(Default)]
struct RecordingSink {
    toasts: Mutex<Vec<String>>,
    statuses: Mutex<Vec<String>>,
    logs: Mutex<Vec<(String, String)>>,
}

impl UiSink for RecordingSink {
    fn toast(&self, text: &str) {
        self.toasts.lock().unwrap().push(text.to_string());
    }

    fn status(&self, text: &str) {
        self.statuses.lock().unwrap().push(text.to_string());
    }

    fn log(&self, level: &str, message: &str) {
        self.logs
            .lock()
            .unwrap()
            .push((level.to_string(), message.to_string()));
    }
}

fn setup(
    perms: PluginPermissions,
    cwd: PathBuf,
    config: BTreeMap<String, Value>,
) -> (Lua, LuaApiContext, Arc<RecordingSink>) {
    let sink = Arc::new(RecordingSink::default());
    let ctx = LuaApiContext::new(perms, cwd, sink.clone()).with_config(config);
    let lua = create_sandboxed_lua().unwrap();
    install_pled_api(&lua, &ctx).unwrap();
    (lua, ctx, sink)
}

#[test]
fn toast_status_log_and_cwd_record_effects_and_redact_logs() {
    let dir = tempfile::tempdir().unwrap();
    let (lua, ctx, sink) = setup(
        PluginPermissions::default(),
        dir.path().to_path_buf(),
        BTreeMap::new(),
    );

    let cwd: String = lua
        .load(
            r#"
            pled.toast("hello toast")
            pled.status("hello status")
            pled.log("warn", "api_key=supersecret token=abc123 Bearer myjwt999 sk-1234567890abcdef1234")
            pled.log("plain info message")
            return pled.cwd()
            "#,
        )
        .eval()
        .unwrap();

    assert_eq!(cwd, dir.path().to_string_lossy());
    assert_eq!(*sink.toasts.lock().unwrap(), vec!["hello toast"]);
    assert_eq!(*sink.statuses.lock().unwrap(), vec!["hello status"]);

    let logs = sink.logs.lock().unwrap().clone();
    assert_eq!(logs.len(), 2);
    assert_eq!(logs[0].0, "warn");
    assert!(!logs[0].1.contains("supersecret"), "{}", logs[0].1);
    assert!(!logs[0].1.contains("abc123"), "{}", logs[0].1);
    assert!(!logs[0].1.contains("myjwt999"), "{}", logs[0].1);
    assert!(
        !logs[0].1.contains("sk-1234567890abcdef1234"),
        "{}",
        logs[0].1
    );
    assert!(logs[0].1.contains("[REDACTED]"), "{}", logs[0].1);
    assert_eq!(
        logs[1],
        ("info".to_string(), "plain info message".to_string())
    );

    let effects = ctx.drain_effects();
    assert_eq!(effects.len(), 4);
    assert_eq!(effects[0], PluginEffect::Toast("hello toast".to_string()));
    assert_eq!(effects[1], PluginEffect::Status("hello status".to_string()));
    assert!(matches!(
        &effects[2],
        PluginEffect::Log {
            level: PluginLogLevel::Warn,
            ..
        }
    ));
    assert_eq!(
        effects[3],
        PluginEffect::Log {
            level: PluginLogLevel::Info,
            message: "plain info message".to_string(),
        }
    );
    assert!(ctx.drain_effects().is_empty());
}

#[test]
fn pled_log_redacts_table_secret_fields() {
    let dir = tempfile::tempdir().unwrap();
    let (lua, ctx, _sink) = setup(
        PluginPermissions::default(),
        dir.path().to_path_buf(),
        BTreeMap::new(),
    );

    lua.load(r#"pled.log({ user = "alice", password = "hunter2password" })"#)
        .exec()
        .unwrap();

    let effects = ctx.drain_effects();
    assert_eq!(effects.len(), 1);
    match &effects[0] {
        PluginEffect::Log { message, .. } => {
            assert!(message.contains("alice"), "{message}");
            assert!(!message.contains("hunter2password"), "{message}");
            assert!(message.contains("[REDACTED]"), "{message}");
        }
        other => panic!("expected log effect, got {other:?}"),
    }
}

#[test]
fn pled_json_roundtrip_and_errors() {
    let dir = tempfile::tempdir().unwrap();
    let (lua, _ctx, _sink) = setup(
        PluginPermissions::default(),
        dir.path().to_path_buf(),
        BTreeMap::new(),
    );

    let result: String = lua
        .load(
            r#"
            local parsed = pled.json.decode('{"a":1,"b":["x","y"],"ok":true}')
            assert(parsed.a == 1 and parsed.b[2] == "y" and parsed.ok == true)
            return pled.json.encode({ msg = "hi", n = 42 })
            "#,
        )
        .eval()
        .unwrap();

    let decoded: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(decoded, json!({ "msg": "hi", "n": 42 }));

    let bad = lua.load(r#"return pled.json.decode("{bad json")"#).exec();
    assert!(bad.is_err());
}

#[test]
fn read_file_permission_denied_allowed_and_traversal_blocked() {
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("note.txt"), "inside content").unwrap();
    std::fs::write(outside.path().join("secret.txt"), "outside content").unwrap();

    // Denied by default
    let (lua_denied, _, _) = setup(
        PluginPermissions::default(),
        root.path().to_path_buf(),
        BTreeMap::new(),
    );
    let err = map_lua_error(
        lua_denied
            .load(r#"return pled.read_file("note.txt")"#)
            .exec()
            .unwrap_err(),
    );
    assert!(matches!(err, PluginError::PermissionDenied(_)), "{err:?}");

    // Allowed within cwd, blocked outside cwd
    let (lua_ok, _, _) = setup(
        PluginPermissions {
            read_file: true,
            ..Default::default()
        },
        root.path().to_path_buf(),
        BTreeMap::new(),
    );
    let content: String = lua_ok
        .load(r#"return pled.read_file("note.txt")"#)
        .eval()
        .unwrap();
    assert_eq!(content, "inside content");

    let outside_path = outside.path().join("secret.txt");
    let escape_res = lua_ok
        .load(format!(
            r#"return pled.read_file("{}")"#,
            outside_path.to_string_lossy().replace('\\', "/")
        ))
        .exec();
    assert!(escape_res.is_err(), "reading outside cwd must fail");

    let traversal_res = lua_ok
        .load(format!(
            r#"return pled.read_file("../{}/secret.txt")"#,
            outside.path().file_name().unwrap().to_string_lossy()
        ))
        .exec();
    assert!(traversal_res.is_err(), "traversal outside cwd must fail");
}

#[test]
fn read_file_enforces_max_size() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("big.txt"), "0123456789abcdef").unwrap();

    let sink = Arc::new(RecordingSink::default());
    let ctx = LuaApiContext::new(
        PluginPermissions {
            read_file: true,
            ..Default::default()
        },
        root.path().to_path_buf(),
        sink,
    )
    .with_max_read_bytes(8);
    let lua = create_sandboxed_lua().unwrap();
    install_pled_api(&lua, &ctx).unwrap();

    let err = lua
        .load(r#"return pled.read_file("big.txt")"#)
        .exec()
        .unwrap_err();
    assert!(err.to_string().contains("maximum allowed size"), "{err}");
}

#[test]
fn glob_permission_denied_allowed_and_traversal_blocked() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join("src/sub")).unwrap();
    std::fs::write(root.path().join("src/main.rs"), "fn main() {}").unwrap();
    std::fs::write(root.path().join("src/sub/lib.rs"), "").unwrap();
    std::fs::write(root.path().join("README.md"), "").unwrap();

    let (lua_denied, _, _) = setup(
        PluginPermissions::default(),
        root.path().to_path_buf(),
        BTreeMap::new(),
    );
    let err = map_lua_error(
        lua_denied
            .load(r#"return pled.glob("**/*.rs")"#)
            .exec()
            .unwrap_err(),
    );
    assert!(matches!(err, PluginError::PermissionDenied(_)), "{err:?}");

    let (lua_ok, _, _) = setup(
        PluginPermissions {
            glob: true,
            ..Default::default()
        },
        root.path().to_path_buf(),
        BTreeMap::new(),
    );
    let matches: Vec<String> = lua_ok
        .load(r#"return pled.glob("src/**/*.rs")"#)
        .eval()
        .unwrap();
    assert_eq!(matches, vec!["src/main.rs", "src/sub/lib.rs"]);

    assert!(
        lua_ok
            .load(r#"return pled.glob("../**/*.rs")"#)
            .exec()
            .is_err()
    );
    assert!(lua_ok.load(r#"return pled.glob("/etc/*")"#).exec().is_err());
}

#[test]
fn config_permission_and_secret_redaction() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = BTreeMap::new();
    cfg.insert("theme".to_string(), json!("dark"));
    cfg.insert("api_key".to_string(), json!("super-secret-key"));
    cfg.insert(
        "nested".to_string(),
        json!({
            "endpoint": "https://example.com",
            "auth_token": "tok-123456",
            "password": "pw-value"
        }),
    );

    let (lua_denied, _, _) = setup(
        PluginPermissions::default(),
        dir.path().to_path_buf(),
        cfg.clone(),
    );
    let err = map_lua_error(
        lua_denied
            .load(r#"return pled.config("theme")"#)
            .exec()
            .unwrap_err(),
    );
    assert!(matches!(err, PluginError::PermissionDenied(_)), "{err:?}");

    let (lua_ok, _, _) = setup(
        PluginPermissions {
            config: true,
            ..Default::default()
        },
        dir.path().to_path_buf(),
        cfg.clone(),
    );
    let all: Value = lua_ok
        .from_value(lua_ok.load(r#"return pled.config()"#).eval().unwrap())
        .unwrap();
    assert_eq!(all["theme"], "dark");
    assert_eq!(all["api_key"], "[REDACTED]");
    assert_eq!(all["nested"]["endpoint"], "https://example.com");
    assert_eq!(all["nested"]["auth_token"], "[REDACTED]");
    assert_eq!(all["nested"]["password"], "[REDACTED]");

    let direct_secret: String = lua_ok
        .load(r#"return pled.config("nested.auth_token")"#)
        .eval()
        .unwrap();
    assert_eq!(direct_secret, "[REDACTED]");

    // Prefix allowlist
    let (lua_scoped, _, _) = setup(
        PluginPermissions {
            config: true,
            allowed_config_keys: vec!["theme".to_string()],
            ..Default::default()
        },
        dir.path().to_path_buf(),
        cfg,
    );
    let theme: String = lua_scoped
        .load(r#"return pled.config("theme")"#)
        .eval()
        .unwrap();
    assert_eq!(theme, "dark");
    let blocked = map_lua_error(
        lua_scoped
            .load(r#"return pled.config("nested.endpoint")"#)
            .exec()
            .unwrap_err(),
    );
    assert!(
        matches!(blocked, PluginError::PermissionDenied(_)),
        "{blocked:?}"
    );
}

#[cfg(unix)]
#[test]
fn exec_permission_allowlist_output_cap_and_timeout() {
    let dir = tempfile::tempdir().unwrap();

    // Denied by default
    let (lua_denied, _, _) = setup(
        PluginPermissions::default(),
        dir.path().to_path_buf(),
        BTreeMap::new(),
    );
    let err = map_lua_error(
        lua_denied
            .load(r#"return pled.exec("echo", {"hi"})"#)
            .exec()
            .unwrap_err(),
    );
    assert!(matches!(err, PluginError::PermissionDenied(_)), "{err:?}");

    // Allowed command
    let sink = Arc::new(RecordingSink::default());
    let ctx = LuaApiContext::new(
        PluginPermissions {
            exec: true,
            allowed_commands: vec!["echo".to_string(), "sleep".to_string()],
            ..Default::default()
        },
        dir.path().to_path_buf(),
        sink,
    )
    .with_exec_timeout(Duration::from_millis(120))
    .with_max_exec_output_bytes(5);
    let lua = create_sandboxed_lua().unwrap();
    install_pled_api(&lua, &ctx).unwrap();

    let res: Value = lua
        .from_value(
            lua.load(r#"return pled.exec("echo", {"hello world"})"#)
                .eval()
                .unwrap(),
        )
        .unwrap();
    assert_eq!(res["ok"], true);
    assert_eq!(res["code"], 0);
    assert_eq!(res["stdout"], "hello");
    assert_eq!(res["truncated"], true);

    // Command not in allowlist
    let disallowed = map_lua_error(
        lua.load(r#"return pled.exec("cat", {"/etc/hosts"})"#)
            .exec()
            .unwrap_err(),
    );
    assert!(
        matches!(disallowed, PluginError::PermissionDenied(_)),
        "{disallowed:?}"
    );

    // Timeout
    let timed_out = lua
        .load(r#"return pled.exec("sleep", {"5"})"#)
        .exec()
        .unwrap_err();
    assert!(timed_out.to_string().contains("timed out"), "{timed_out}");
}

#[test]
fn effects_buffer_is_bounded() {
    let dir = tempfile::tempdir().unwrap();
    let (lua, ctx, _) = setup(
        PluginPermissions::default(),
        dir.path().to_path_buf(),
        BTreeMap::new(),
    );
    lua.load(format!(
        r#"
        for i = 1, {} do
            pled.toast("msg-" .. i)
        end
        "#,
        MAX_RECORDED_EFFECTS + 20
    ))
    .exec()
    .unwrap();

    let effects = ctx.drain_effects();
    assert_eq!(effects.len(), MAX_RECORDED_EFFECTS);
    assert_eq!(
        effects.last(),
        Some(&PluginEffect::Toast(format!(
            "msg-{}",
            MAX_RECORDED_EFFECTS + 20
        )))
    );
}
