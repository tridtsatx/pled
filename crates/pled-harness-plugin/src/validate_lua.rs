//! Side-effect-free Lua compilation and static API/permission checks for
//! [`crate::validate::validate_plugin_dir`].

use std::path::{Path, PathBuf};

use mlua::chunk::ChunkMode;

use crate::lua_sandbox::create_sandboxed_lua;
use crate::types::PluginPermissions;
use crate::validate::{MAX_LUA_FILES, MAX_LUA_SCRIPT_BYTES, PluginValidationReport, rel_display};

pub(crate) fn validate_lua_files(
    canon_dir: &Path,
    lua_files: &[PathBuf],
    perms: &PluginPermissions,
    report: &mut PluginValidationReport,
) {
    if lua_files.len() > MAX_LUA_FILES {
        report.error(
            "too_many_lua_files",
            format!("plugin exceeds maximum of {MAX_LUA_FILES} Lua files"),
            None,
        );
        return;
    }

    let lua = match create_sandboxed_lua() {
        Ok(vm) => vm,
        Err(e) => {
            report.error(
                "sandbox_init",
                format!("failed to initialize Lua sandbox: {e}"),
                None,
            );
            return;
        }
    };

    for file in lua_files {
        let rel = rel_display(canon_dir, file);
        let meta = match std::fs::metadata(file) {
            Ok(m) => m,
            Err(e) => {
                report.error("unreadable_lua", format!("failed to stat script: {e}"), rel);
                continue;
            }
        };
        if meta.len() > MAX_LUA_SCRIPT_BYTES {
            report.error(
                "lua_script_too_large",
                format!("Lua script exceeds maximum of {MAX_LUA_SCRIPT_BYTES} bytes"),
                rel,
            );
            continue;
        }
        let source = match std::fs::read_to_string(file) {
            Ok(s) => s,
            Err(e) => {
                report.error("unreadable_lua", format!("failed to read script: {e}"), rel);
                continue;
            }
        };

        // Compile only (ChunkMode::Text) without executing to avoid side effects.
        if let Err(e) = lua
            .load(&source)
            .set_name(rel.as_deref().unwrap_or("plugin.lua"))
            .set_mode(ChunkMode::Text)
            .into_function()
        {
            report.error(
                "lua_compile_error",
                format!("Lua compile error: {e}"),
                rel.clone(),
            );
        }

        let code = strip_lua_comments_and_strings(&source);
        scan_disallowed_apis(&code, rel.as_deref(), report);
        scan_undeclared_pled_apis(&code, perms, rel.as_deref(), report);
    }
}

fn scan_disallowed_apis(code: &str, rel_path: Option<&str>, report: &mut PluginValidationReport) {
    const DISALLOWED_MODULES: &[&str] = &["io", "os", "debug", "package"];
    const DISALLOWED_CALLS: &[&str] = &[
        "require",
        "loadfile",
        "dofile",
        "loadstring",
        "load",
        "collectgarbage",
    ];
    let bytes = code.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if is_ident_start(bytes[i]) {
            let prev = if i > 0 { Some(bytes[i - 1]) } else { None };
            let is_member = matches!(prev, Some(b'.' | b':'));
            let start = i;
            i += 1;
            while i < bytes.len() && is_ident_cont(bytes[i]) {
                i += 1;
            }
            if is_member {
                continue;
            }
            let ident = &code[start..i];
            let next_non_ws = skip_ws(bytes, i);
            let next_byte = bytes.get(next_non_ws).copied();

            if DISALLOWED_MODULES.contains(&ident) && matches!(next_byte, Some(b'.' | b'[')) {
                report.error(
                    "disallowed_api",
                    format!("disallowed Lua API '{ident}'"),
                    rel_path.map(str::to_string),
                );
            } else if ident == "string" && next_byte == Some(b'.') {
                let after_dot = skip_ws(bytes, next_non_ws + 1);
                if code[after_dot..].starts_with("dump")
                    && !bytes.get(after_dot + 4).is_some_and(|&b| is_ident_cont(b))
                {
                    report.error(
                        "disallowed_api",
                        "disallowed Lua API 'string.dump'",
                        rel_path.map(str::to_string),
                    );
                }
            } else if DISALLOWED_CALLS.contains(&ident)
                && matches!(next_byte, Some(b'(' | b'"' | b'\'' | b'{'))
            {
                report.error(
                    "disallowed_api",
                    format!("disallowed Lua API '{ident}'"),
                    rel_path.map(str::to_string),
                );
            }
        } else {
            i += 1;
        }
    }
}

fn scan_undeclared_pled_apis(
    code: &str,
    perms: &PluginPermissions,
    rel_path: Option<&str>,
    report: &mut PluginValidationReport,
) {
    let checks: &[(&str, bool)] = &[
        ("pled.read_file", perms.read_file),
        ("pled.glob", perms.glob),
        ("pled.config", perms.config),
        ("pled.exec", perms.exec),
    ];
    for &(token, granted) in checks {
        if !granted && contains_token(code, token) {
            report.warn(
                "undeclared_permission",
                format!("script references '{token}' without declaring its permission"),
                rel_path.map(str::to_string),
            );
        }
    }
}

fn contains_token(code: &str, token: &str) -> bool {
    let mut start = 0;
    while let Some(pos) = code[start..].find(token) {
        let abs = start + pos;
        let prev_ok = abs == 0 || {
            let b = code.as_bytes()[abs - 1];
            !is_ident_cont(b) && b != b'.' && b != b':'
        };
        let end = abs + token.len();
        let next_ok = !code.as_bytes().get(end).is_some_and(|&b| is_ident_cont(b));
        if prev_ok && next_ok {
            return true;
        }
        start = end;
    }
    false
}

/// Replaces Lua comments and string literal bodies so static API scans do not
/// flag identifiers inside comments or string constants.
fn strip_lua_comments_and_strings(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut out = String::with_capacity(source.len());
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'-' && bytes.get(i + 1) == Some(&b'-') {
            i += 2;
            if let Some(level) = long_bracket_level(bytes, i) {
                i = skip_long_bracket(bytes, i, level);
            } else {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            out.push(' ');
            continue;
        }
        if matches!(bytes[i], b'"' | b'\'') {
            let quote = bytes[i];
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i = (i + 2).min(bytes.len());
                } else if bytes[i] == quote {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            out.push_str("\"\"");
            continue;
        }
        if let Some(level) = long_bracket_level(bytes, i) {
            i = skip_long_bracket(bytes, i, level);
            out.push_str("\"\"");
            continue;
        }
        let Some(ch) = source[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn long_bracket_level(bytes: &[u8], start: usize) -> Option<usize> {
    if bytes.get(start) != Some(&b'[') {
        return None;
    }
    let mut i = start + 1;
    while bytes.get(i) == Some(&b'=') {
        i += 1;
    }
    if bytes.get(i) == Some(&b'[') {
        Some(i - start - 1)
    } else {
        None
    }
}

fn skip_long_bracket(bytes: &[u8], start: usize, level: usize) -> usize {
    let mut i = start + level + 2;
    while i < bytes.len() {
        if bytes[i] == b']' {
            let mut eq = 0;
            while eq < level && bytes.get(i + 1 + eq) == Some(&b'=') {
                eq += 1;
            }
            if eq == level && bytes.get(i + 1 + eq) == Some(&b']') {
                return i + level + 2;
            }
        }
        i += 1;
    }
    bytes.len()
}

fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_cont(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}
