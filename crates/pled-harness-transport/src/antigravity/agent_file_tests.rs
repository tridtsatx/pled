use std::fs;
#[cfg(unix)]
use std::time::{Duration, SystemTime};

use super::*;

#[test]
fn render_and_write_agent_file_with_0700_dir() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("agy-data");

    let workspace =
        write_agent_file(&data_dir, "You are Pled Harness.\nBe concise.", false, 3600).unwrap();
    assert_eq!(workspace.path().parent(), Some(data_dir.as_path()));
    let path = workspace.path().join(".agents/agents/pled.md");
    let contents = fs::read_to_string(&path).unwrap();
    assert!(contents.starts_with("---\nname: pled\n"));
    assert!(contents.contains("mainAgent: true\n"));
    assert!(contents.contains("subagent: false\n"));
    assert!(contents.contains("excludeDefaultComponents: true\n"));
    assert!(contents.contains("inheritCustomizations: false\n"));
    assert!(!contents.contains("inheritMcp:"));
    assert!(contents.contains("tools: []\n"));
    let server = crate::MCP_SERVER_NAME;
    assert!(
        contents.contains(&format!(
            "mcpServers:\n  - name: {server}\n    timeoutSeconds: 3600\n"
        )),
        "frontmatter must whitelist the injected MCP server with timeoutSeconds, got:\n{contents}"
    );
    assert!(
        !contents.contains(&format!("mcpServers: [{server}]")),
        "frontmatter must not use string-list mcpServers syntax, got:\n{contents}"
    );
    assert!(contents.ends_with("---\n\nYou are Pled Harness.\nBe concise.\n"));

    let pid_text = fs::read_to_string(workspace.path().join(PID_FILE)).unwrap();
    assert_eq!(pid_text, std::process::id().to_string());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&data_dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
    }

    let next = write_agent_file(&data_dir, "Updated stable prompt", false, 10).unwrap();
    let updated = fs::read_to_string(next.path().join(".agents/agents/pled.md")).unwrap();
    assert!(updated.contains("timeoutSeconds: 30\n"), "{updated}");
    assert!(updated.ends_with("---\n\nUpdated stable prompt\n"));
    assert_eq!(fs::read_to_string(&path).unwrap(), contents);
    drop(workspace);
    assert!(!path.exists());
}

#[test]
fn render_agent_file_with_native_web_search_keeps_mcp_object_list() {
    let server = crate::MCP_SERVER_NAME;
    let rendered = render_agent_file("System prompt.", true, 7200);
    assert!(rendered.contains("tools:\n  - search_web\n"), "{rendered}");
    assert!(!rendered.contains("tools: []\n"), "{rendered}");
    assert!(
        rendered.contains(&format!(
            "mcpServers:\n  - name: {server}\n    timeoutSeconds: 7200\n"
        )),
        "{rendered}"
    );
    assert!(rendered.contains("excludeDefaultComponents: true\n"));
    assert!(rendered.contains("inheritCustomizations: false\n"));
    assert!(rendered.ends_with("---\n\nSystem prompt.\n"));
}

#[cfg(unix)]
#[test]
fn cleanup_orphan_workspaces_removes_dead_pid_and_keeps_live_pid() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path();

    let live_ws = data_dir.join("workspace-live");
    fs::create_dir_all(&live_ws).unwrap();
    fs::write(live_ws.join(PID_FILE), std::process::id().to_string()).unwrap();

    let dead_ws = data_dir.join("workspace-dead");
    fs::create_dir_all(&dead_ws).unwrap();
    fs::write(dead_ws.join(PID_FILE), "999999").unwrap();

    let fresh_no_pid = data_dir.join("workspace-nopid-fresh");
    fs::create_dir_all(&fresh_no_pid).unwrap();

    let unrelated = data_dir.join("keep-me");
    fs::create_dir_all(&unrelated).unwrap();

    cleanup_orphan_workspaces(
        data_dir,
        std::process::id(),
        SystemTime::now() + Duration::from_secs(60),
    );
    assert!(live_ws.exists());
    assert!(!dead_ws.exists());
    assert!(fresh_no_pid.exists());
    assert!(unrelated.exists());
}
