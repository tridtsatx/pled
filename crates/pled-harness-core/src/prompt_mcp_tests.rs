//! The `## MCP Servers` section: the cli-mode index, where it sits, and that it
//! is as stable as the rest of the dynamic part.

use pled_harness_mcp::cli_index::{CliServer, render_index};

use super::prompt_tests::{tool, tools_ctx};
use super::*;

fn index() -> String {
    render_index(&[CliServer {
        name: "github".into(),
        description: "GitHub issues.".into(),
        tools: Some(31),
    }])
    .expect("index")
}

#[test]
fn an_agent_with_bash_sees_the_index_after_the_skills_and_before_the_tools() {
    let tools = [tool("bash", "Run a command."), tool("read", "Read a file.")];
    let index = index();
    let mut ctx = tools_ctx(&tools, false);
    ctx.mcp_index = Some(&index);

    let out = system_dynamic(&ctx);

    let section = out.split("## MCP Servers\n").nth(1).expect("section");
    assert!(
        section.starts_with("Their tools have no schemas here"),
        "{out}"
    );
    assert!(
        section.contains("- github (31 tools): GitHub issues.\n"),
        "{out}"
    );
    // The same inputs render the same bytes: nothing in it moves between steps.
    assert_eq!(out, system_dynamic(&ctx));
}

#[test]
fn without_bash_there_is_no_way_to_use_the_index_so_it_is_not_shown() {
    let tools = [tool("read", "Read a file.")];
    let index = index();
    let mut ctx = tools_ctx(&tools, true);
    ctx.mcp_index = Some(&index);
    assert!(!system_dynamic(&ctx).contains("## MCP Servers"));
}

#[test]
fn no_cli_servers_leave_the_prompt_as_it_was() {
    let tools = [tool("bash", "Run a command.")];
    let ctx = tools_ctx(&tools, false);
    assert!(!system_dynamic(&ctx).contains("MCP"));
}
