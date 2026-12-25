use std::fs;

use super::*;

#[test]
fn render_and_write_agent_file_with_0700_dir() {
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("agy-data");

    let workspace = write_agent_file(&data_dir, "You are Pled Harness.\nBe concise.").unwrap();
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
    // Verified live on agy 1.5.24: `mcpServers` must be a list of objects (`- name: p`);
    // string-list syntax `[p]` causes silent fallback to the default agent.
    let server = crate::MCP_SERVER_NAME;
    assert!(
        contents.contains(&format!("mcpServers:\n  - name: {server}\n")),
        "frontmatter must whitelist the injected MCP server as an object list, got:\n{contents}"
    );
    assert!(
        !contents.contains(&format!("mcpServers: [{server}]")),
        "frontmatter must not use string-list mcpServers syntax, got:\n{contents}"
    );
    assert!(contents.ends_with("---\n\nYou are Pled Harness.\nBe concise.\n"));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&data_dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
    }

    let next = write_agent_file(&data_dir, "Updated stable prompt").unwrap();
    let updated = fs::read_to_string(next.path().join(".agents/agents/pled.md")).unwrap();
    assert!(updated.ends_with("---\n\nUpdated stable prompt\n"));
    assert_eq!(fs::read_to_string(&path).unwrap(), contents);
    drop(workspace);
    assert!(!path.exists());
}
