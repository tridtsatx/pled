//! `npx` is `npx.cmd` on Windows: the command is found through the server's own `PATH`.

use std::path::PathBuf;

use pled_harness_types::McpServerConfig;

use super::program;

fn config(command: &str, path: &std::path::Path) -> McpServerConfig {
    McpServerConfig {
        command: command.to_string(),
        env: [("PATH".to_string(), path.display().to_string())].into(),
        ..McpServerConfig::default()
    }
}

#[test]
fn a_bare_npx_is_the_cmd_shim_on_the_servers_path() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("npx"), "#!/bin/sh\n").expect("script");
    std::fs::write(dir.path().join("npx.cmd"), "@echo off\r\n").expect("shim");

    assert_eq!(
        program(&config("npx", dir.path())),
        dir.path().join("npx.cmd")
    );
}

#[test]
fn a_command_that_is_nowhere_is_left_as_written() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert_eq!(
        program(&config("pled-no-such-server", dir.path())),
        PathBuf::from("pled-no-such-server")
    );
}
