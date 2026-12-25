//! Static prompt contract (`## About This Harness`, size, docs links) and the
//! dynamic additions of B.3 (instructions note, `## Subagent Kinds`, the
//! subagent validation rule).

use super::prompt_tests::{tool, tools_ctx};
use super::*;

// 3 100: the code-comment rule (owner request, 2026-12-09) did not fit in 3 000.
// 3 300: the anti-poll rule (never poll tasks or subagents; the end wakes you).
const MAX_STATIC_BYTES: usize = 3_300;

#[test]
fn static_prompt_fits_its_budget_and_is_byte_stable() {
    let s = system_static(pled_harness_types::PromptVariant::Full);
    assert!(s.len() <= MAX_STATIC_BYTES, "{} bytes", s.len());
    assert_eq!(
        s.as_bytes(),
        system_static(pled_harness_types::PromptVariant::Full).as_bytes()
    );
    assert!(!s.contains("## Large Files"));
    assert!(!s.contains("## Self-Knowledge"));
}

#[test]
fn static_prompt_steers_file_changes_away_from_shell_rewrites() {
    let s = system_static(pled_harness_types::PromptVariant::Full);
    assert!(s.contains("Change files with `edit` or `write`, never with `sed -i`"));
    for escape in [
        "`perl -pi`",
        "`awk -i inplace`",
        "shell redirection",
        "interpreter one-liners",
    ] {
        assert!(s.contains(escape), "{escape}");
    }
}

#[test]
fn about_harness_forbids_inspecting_the_installation() {
    let s = system_static(pled_harness_types::PromptVariant::Full);
    assert!(s.contains("## About This Harness"));
    assert!(s.contains("Never inspect the harness's installation or state"));
    for target in [
        "binary",
        "config, provider or auth files",
        "database",
        "logs or sockets",
    ] {
        assert!(s.contains(target), "{target}");
    }
    assert!(s.contains("unless the user asked you to work on that code"));
    assert!(s.contains("say you do not know"));
    assert!(s.contains("A tool you were not given is one you do not have"));
    assert!(s.contains("/config"));
}

/// The case that sent the model into config files: picking a subagent's model.
#[test]
fn subagents_section_says_how_to_pick_a_model() {
    let s = system_static(pled_harness_types::PromptVariant::Full);
    assert!(s.contains("`spawn` `model` and `effort`"));
    assert!(s.contains("`agent models` lists the models"));
    assert!(s.contains("`pled://docs/subagents`"));
}

#[test]
fn inline_doc_list_equals_the_docs_index() {
    let s = system_static(pled_harness_types::PromptVariant::Full);
    let list = s
        .split("opens one: ")
        .nth(1)
        .and_then(|rest| rest.split('.').next())
        .expect("inline doc list");
    let inline: Vec<&str> = list.split(", ").collect();
    let names: Vec<&str> = pled_harness_tools::docs::names().collect();
    assert_eq!(inline, names);
}

#[test]
fn every_pled_docs_link_in_the_static_prompt_resolves() {
    let s = system_static(pled_harness_types::PromptVariant::Full);
    let mut links = 0;
    for (at, _) in s.match_indices(pled_harness_tools::docs::INDEX) {
        let url: String = s[at..]
            .chars()
            .take_while(|c| !matches!(c, '`' | ' ' | ',' | ';' | ')'))
            .collect();
        // `pled://docs/<name>` is the placeholder of the grammar, not a link.
        if url.starts_with("pled://docs/<") {
            continue;
        }
        links += 1;
        assert!(pled_harness_tools::docs::resolve(&url).is_ok(), "{url}");
    }
    assert!(links >= 2, "{links}");
}

fn kind(name: &str, description: &str) -> pled_harness_tools::host::AgentKindDef {
    pled_harness_tools::host::AgentKindDef {
        name: name.to_string(),
        description: description.to_string(),
        tools: None,
        model: None,
        prompt: String::new(),
        path: std::path::PathBuf::from(format!("/agents/{name}.md")),
    }
}

#[test]
fn kinds_section_is_capped() {
    assert_eq!(agent_kinds_section(&[]), None);

    let few = agent_kinds_section(&[kind("explore", "Read-only\n  search.")]).expect("kinds");
    assert_eq!(few, "- explore: Read-only search.\n");

    let many: Vec<_> = (0..MAX_LISTED_KINDS + 3)
        .map(|i| kind(&format!("k{i:02}"), &"d".repeat(300)))
        .collect();
    let out = agent_kinds_section(&many).expect("kinds");
    assert_eq!(out.lines().count(), MAX_LISTED_KINDS + 1);
    assert!(out.ends_with("- … 3 more: `agent kinds`\n"), "{out}");
    assert!(out.contains(&format!("- k00: {}\n", "d".repeat(200))));
    assert!(!out.contains(&"d".repeat(201)));

    let exact: Vec<_> = (0..MAX_LISTED_KINDS)
        .map(|i| kind(&format!("k{i:02}"), "x"))
        .collect();
    assert!(!agent_kinds_section(&exact).expect("kinds").contains("more"));
}

#[test]
fn kinds_section_is_shown_to_the_orchestrator_only() {
    let kinds = "- explore: Read-only search.\n";
    let with_agent = vec![tool("agent", "Agents."), tool("read", "Read.")];

    let mut ctx = tools_ctx(&with_agent, false);
    ctx.agent_kinds = Some(kinds);
    let out = system_dynamic(&ctx);
    assert!(out.contains("## Subagent Kinds\n- explore: "), "{out}");

    ctx.is_subagent = true;
    assert!(!system_dynamic(&ctx).contains("## Subagent Kinds"));

    let without_agent = vec![tool("read", "Read.")];
    let mut ctx = tools_ctx(&without_agent, false);
    ctx.agent_kinds = Some(kinds);
    assert!(!system_dynamic(&ctx).contains("## Subagent Kinds"));
}

#[test]
fn turn_cache_lists_builtin_and_project_kinds() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(proj.join(".pled/agents")).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(
        proj.join(".pled/agents/reviewer.md"),
        "---\nname: reviewer\ndescription: Reviews diffs.\n---\nReview.\n",
    )
    .unwrap();
    let cache =
        TurnPromptCache::with_options(&proj, Some(&home), 1_000, 0, &InstructionSources::default());
    let kinds = cache.agent_kinds.expect("kinds");
    assert!(kinds.contains("- reviewer: Reviews diffs.\n"), "{kinds}");
    assert!(kinds.contains("- explore: "), "{kinds}");
}

#[test]
fn subagent_role_carries_the_validation_rule() {
    let tools = vec![tool("read", "Read.")];
    let out = system_dynamic(&tools_ctx(&tools, true));
    assert!(out.contains(
        "Do not run formatters, linters, project-wide builds or full test suites unless your brief asks"
    ));
    assert!(out.contains("Scoped checks of your own change are fine."));
}

#[test]
fn instructions_note_only_with_instructions() {
    let note = "do not search for AGENTS.md, PLED.md or other instruction files";

    let mut ctx = tools_ctx(&[], false);
    assert!(!system_dynamic(&ctx).contains(note));
    ctx.instructions = Some("Use tabs.");
    let out = system_dynamic(&ctx);
    let at = out.find("## Project Instructions\n").expect("instructions");
    assert!(out[at..].contains(note));
    assert!(out.contains("Use tabs."));
}

/// The user asked that the model not be told it "is Pled Harness": it answers as
/// itself and only knows it runs inside a harness.
#[test]
fn static_prompt_gives_the_model_no_product_identity() {
    let s = system_static(pled_harness_types::PromptVariant::Full);
    assert!(!s.contains("You are Pled Harness"));
    assert!(!s.contains("You are pled"));
    assert!(!s.contains("terminal coding agent"));
}

/// Owner rule: comments are rare and short, but every trap gets one.
#[test]
fn tools_section_sets_the_comment_rule() {
    let s = system_static(pled_harness_types::PromptVariant::Full);
    assert!(s.contains("Code comments: brief and rare"));
    assert!(s.contains("never restate the code"));
    assert!(s.contains("always flag a trap"));
}

/// Files the agent hands over render as cards in the GUI (`pled://` links).
#[test]
fn static_prompt_asks_for_pled_file_links() {
    assert!(
        system_static(pled_harness_types::PromptVariant::Full)
            .contains("Link files you hand over as `pled://file/<path>`.")
    );
}
