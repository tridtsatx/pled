use std::ffi::OsStr;

use super::*;

fn removed(command: &Command, name: &str) -> bool {
    command
        .get_envs()
        .any(|(n, value)| n == OsStr::new(name) && value.is_none())
}

#[test]
fn explicit_loader_variables_are_dropped_and_ordinary_ones_kept() {
    let mut command = Command::new("true");
    command
        .env("LD_PRELOAD", "/tmp/evil.so")
        .env("DYLD_INSERT_LIBRARIES", "/tmp/evil.dylib")
        .env("GCONV_PATH", "/tmp/gconv")
        .env("FOO", "bar");
    scrub_loader_env(&mut command);
    for name in ["LD_PRELOAD", "DYLD_INSERT_LIBRARIES", "GCONV_PATH"] {
        assert!(removed(&command, name), "{name}");
    }
    assert!(
        command
            .get_envs()
            .any(|(n, v)| n == "FOO" && v == Some(OsStr::new("bar")))
    );
}

#[test]
fn an_inherited_loader_variable_is_removed_too() {
    // PATH is inherited by every test process; a LD_* name cannot be set safely
    // here, so check the rule on the names the daemon environment really has.
    let mut command = Command::new("true");
    scrub_loader_env(&mut command);
    for (name, _) in std::env::vars_os() {
        let text = name.to_string_lossy();
        if text.starts_with("LD_") || text.starts_with("DYLD_") {
            assert!(removed(&command, &text), "{text}");
        }
    }
    assert!(!removed(&command, "PATH"));
}
