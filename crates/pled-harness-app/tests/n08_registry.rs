//! Isolate the process-wide command registry from other tests.

use pled_harness_app::commands::{
    clear_dynamic_commands, dynamic_commands, find_command, is_skill, rebuild_dynamic_commands,
    register_skills,
};
use pled_harness_types::{McpServerInfo, PluginInfo, SkillInfo};

#[test]
fn refreshing_plugins_and_mcp_replaces_only_cached_commands() {
    let plugins = [PluginInfo {
        commands: vec!["deploy".into()],
        ..Default::default()
    }];
    let servers = [McpServerInfo {
        name: "docs".into(),
        status: "ready".into(),
        error: None,
        tools: 0,
        resources: 0,
        prompts: 1,
        prompt_names: vec!["lookup".into()],
        auth_required: false,
        oauth_signed_in: false,
    }];
    let skills = [SkillInfo {
        name: "review-pr".into(),
        description: "Review a pull request".into(),
    }];
    register_skills(&skills);
    rebuild_dynamic_commands(&plugins, &[]);
    assert!(find_command("review-pr").is_some());
    assert!(find_command("deploy").is_some());
    rebuild_dynamic_commands(&plugins, &servers);
    assert!(is_skill("review-pr"));
    assert!(find_command("mcp:docs:lookup").is_some());
    assert!(!dynamic_commands().iter().any(|cmd| cmd.name == "review-pr"));

    rebuild_dynamic_commands(&[], &servers);
    assert!(find_command("deploy").is_none());
    assert!(find_command("review-pr").is_some());
    register_skills(&[]);
    assert!(find_command("review-pr").is_none());
    assert!(find_command("mcp:docs:lookup").is_some());
    register_skills(&skills);
    rebuild_dynamic_commands(&[], &[]);
    assert!(find_command("mcp:docs:lookup").is_none());
    assert!(find_command("review-pr").is_some());
    clear_dynamic_commands();
    assert!(!is_skill("review-pr"));
}
