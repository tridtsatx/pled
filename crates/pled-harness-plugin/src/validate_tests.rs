use std::path::PathBuf;

use super::*;

#[test]
fn validates_existing_echo_lua_fixture() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("echo-lua");
    let report = validate_plugin_dir(&dir);
    assert!(report.is_valid(), "issues: {:?}", report.issues);
    assert!(report.errors().next().is_none());
    assert_eq!(
        report.manifest.as_ref().map(|m| m.name.as_str()),
        Some("echo-lua")
    );
}

#[test]
fn rejects_missing_manifest_and_nonexistent_dir() {
    let missing = tempfile::tempdir().unwrap().path().join("nope");
    let report = validate_plugin_dir(&missing);
    assert!(!report.is_valid());
    assert!(report.errors().any(|e| e.code == "missing_dir"));

    let empty = tempfile::tempdir().unwrap();
    let report2 = validate_plugin_dir(empty.path());
    assert!(!report2.is_valid());
    assert!(report2.errors().any(|e| e.code == "missing_manifest"));
}

#[test]
fn rejects_syntax_error_and_does_not_execute_script() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("executed.txt");
    std::fs::write(
        dir.path().join("plugin.toml"),
        r#"
name = "side-effect-check"
version = "0.1.0"
kind = "lua"
"#,
    )
    .unwrap();
    // Valid Lua that would loop forever if executed during validation.
    std::fs::write(
        dir.path().join("main.lua"),
        r#"
while true do end
return {}
"#,
    )
    .unwrap();

    let report = validate_plugin_dir(dir.path());
    assert!(report.is_valid(), "issues: {:?}", report.issues);
    assert!(!marker.exists());

    // Now break syntax.
    std::fs::write(dir.path().join("main.lua"), "return { broken = ").unwrap();
    let bad = validate_plugin_dir(dir.path());
    assert!(!bad.is_valid());
    assert!(bad.errors().any(|e| e.code == "lua_compile_error"));
}

#[test]
fn detects_disallowed_apis_without_false_positives_in_comments_or_strings() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("plugin.toml"),
        r#"
name = "unsafe-lua"
version = "0.1.0"
kind = "lua"
"#,
    )
    .unwrap();
    std::fs::write(
        dir.path().join("main.lua"),
        r#"
local f = io.open("/etc/passwd")
os.execute("id")
local mod = require("socket")
local d = debug.getinfo(1)
local p = package.loadlib("x", "y")
local fn = load("return 1")
local b = string.dump(function() end)
return { f = f, mod = mod, d = d, p = p, fn = fn, b = b }
"#,
    )
    .unwrap();

    let report = validate_plugin_dir(dir.path());
    assert!(!report.is_valid());
    let codes: Vec<&str> = report.errors().map(|e| e.code.as_str()).collect();
    assert!(
        codes.iter().filter(|&&c| c == "disallowed_api").count() >= 7,
        "issues: {:?}",
        report.issues
    );

    // Comments and string literals must not trigger disallowed_api errors.
    std::fs::write(
        dir.path().join("main.lua"),
        r#"
-- io.open("x") os.execute("y") require("z")
--[[ debug.sethook() load("bad") ]]
local note = "do not call io.open or os.execute or require('foo')"
local long_note = [[package.path and string.dump(f)]]
local my_io = { open = function() end }
my_io.open()
return { note = note, long_note = long_note }
"#,
    )
    .unwrap();
    let clean = validate_plugin_dir(dir.path());
    assert!(clean.is_valid(), "issues: {:?}", clean.issues);
}

#[test]
fn reports_permission_warnings_and_errors() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("plugin.toml"),
        r#"
name = "perm-check"
version = "1.0.0"
kind = "lua"

[permissions]
exec = true
network = true
env = true
allowed_paths = ["/tmp"]
"#,
    )
    .unwrap();
    std::fs::write(
        dir.path().join("main.lua"),
        r#"
return {
    hooks = {
        turn_start = function()
            local _ = pled.read_file("README.md")
            return nil
        end
    }
}
"#,
    )
    .unwrap();

    let report = validate_plugin_dir(dir.path());
    assert!(report.is_valid(), "issues: {:?}", report.issues);
    let warn_codes: Vec<&str> = report.warnings().map(|w| w.code.as_str()).collect();
    assert!(warn_codes.contains(&"unrestricted_exec"), "{warn_codes:?}");
    assert!(
        warn_codes.contains(&"unused_permission_network"),
        "{warn_codes:?}"
    );
    assert!(
        warn_codes.contains(&"unused_permission_env"),
        "{warn_codes:?}"
    );
    assert!(warn_codes.contains(&"broad_allowed_path"), "{warn_codes:?}");
    assert!(
        warn_codes.contains(&"undeclared_permission"),
        "{warn_codes:?}"
    );
}

#[test]
fn rejects_entry_escape_and_oversized_script() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("plugin.toml"),
        r#"
name = "escape-plug"
version = "1.0.0"
kind = "lua"
entry = "../outside.lua"
"#,
    )
    .unwrap();

    let report = validate_plugin_dir(dir.path());
    assert!(!report.is_valid());
    assert!(report.errors().any(|e| e.code == "entry_escapes_dir"));

    let dir2 = tempfile::tempdir().unwrap();
    std::fs::write(
        dir2.path().join("plugin.toml"),
        r#"
name = "big-plug"
version = "1.0.0"
kind = "lua"
"#,
    )
    .unwrap();
    let oversized = format!(
        "-- {}\nreturn {{}}",
        "a".repeat(MAX_LUA_SCRIPT_BYTES as usize + 1)
    );
    std::fs::write(dir2.path().join("main.lua"), oversized).unwrap();

    let report2 = validate_plugin_dir(dir2.path());
    assert!(!report2.is_valid());
    assert!(
        report2.errors().any(|e| e.code == "lua_script_too_large"),
        "issues: {:?}",
        report2.issues
    );
}

#[test]
fn rejects_bytecode_chunk_in_lua_file() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("plugin.toml"),
        r#"
name = "bytecode-plug"
version = "1.0.0"
kind = "lua"
"#,
    )
    .unwrap();
    std::fs::write(
        dir.path().join("main.lua"),
        b"\x1bLuaT\x00\x19\x93\r\n\x1a\n",
    )
    .unwrap();

    let report = validate_plugin_dir(dir.path());
    assert!(!report.is_valid());
    assert!(
        report
            .errors()
            .any(|e| e.code == "unreadable_lua" || e.code == "lua_compile_error"),
        "issues: {:?}",
        report.issues
    );
}
