use super::*;
use std::sync::Arc;

/// The default sources plus `CLAUDE.md`, as `instruction_files` lists it.
fn with_claude() -> InstructionSources {
    let mut sources = InstructionSources::default();
    sources.names.push("CLAUDE.md".to_string());
    sources
}

#[test]
fn test_load_instructions_order() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home_config");
    let parent = tmp.path().join("parent");
    let child = parent.join("child");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&child).unwrap();

    std::fs::write(home.join("AGENTS.md"), "global agents").unwrap();
    std::fs::write(home.join("PLED.md"), "global pled").unwrap();

    std::fs::write(parent.join("AGENTS.md"), "parent agents").unwrap();
    std::fs::write(parent.join("PLED.md"), "parent pled").unwrap();
    std::fs::write(parent.join("CLAUDE.md"), "parent claude").unwrap();

    std::fs::write(child.join("AGENTS.md"), "child agents").unwrap();
    std::fs::write(child.join("PLED.md"), "child pled").unwrap();
    std::fs::write(child.join("CLAUDE.md"), "child claude").unwrap();

    let default = load_instructions(&child, Some(&home), 100_000).unwrap();
    assert!(
        !default.contains("claude"),
        "CLAUDE.md is not read unless instruction_files lists it: {default}"
    );

    let loaded =
        load_instructions_with_options(&child, Some(&home), 100_000, 0, &with_claude()).unwrap();

    let pos_global_agents = loaded.find("global agents").unwrap();
    let pos_global_pled = loaded.find("global pled").unwrap();
    let pos_parent_agents = loaded.find("parent agents").unwrap();
    let pos_parent_pled = loaded.find("parent pled").unwrap();
    let pos_parent_claude = loaded.find("parent claude").unwrap();
    let pos_child_agents = loaded.find("child agents").unwrap();
    let pos_child_pled = loaded.find("child pled").unwrap();
    let pos_child_claude = loaded.find("child claude").unwrap();

    assert!(pos_global_agents < pos_global_pled);
    assert!(pos_global_pled < pos_parent_agents);
    assert!(pos_parent_agents < pos_parent_pled);
    assert!(pos_parent_pled < pos_parent_claude);
    assert!(pos_parent_claude < pos_child_agents);
    assert!(pos_child_agents < pos_child_pled);
    assert!(pos_child_pled < pos_child_claude);
}

#[test]
fn test_load_memory_skipping_missing_files() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home_config");
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&proj).unwrap();

    // 1. Neither exists -> None, and nothing is created on disk
    assert!(load_memory(&proj, Some(&home), 8000).is_none());
    assert!(!home.join("memory.db").exists());
    assert!(!proj.join(".pled").exists());

    // 2. Only global exists (legacy memory.md is imported as pinned entries)
    std::fs::write(home.join("memory.md"), "- global note 1\n- global note 2\n").unwrap();
    let loaded_global = load_memory(&proj, Some(&home), 8000).unwrap();
    assert!(loaded_global.starts_with("# Memory (global)"));
    assert!(loaded_global.contains("- global note 1"));
    assert!(loaded_global.contains("- global note 2"));
    assert!(loaded_global.contains("`memory` tool"));
    assert!(
        !loaded_global.contains("memory_recall"),
        "a tool the model is not offered"
    );
    assert!(!loaded_global.contains("# Memory (project)"));
    assert!(home.join("memory.md.migrated").exists());

    // 3. Only project exists
    let home2 = tmp.path().join("home_config2");
    let proj2 = tmp.path().join("proj2");
    std::fs::create_dir_all(&home2).unwrap();
    std::fs::create_dir_all(proj2.join(".pled")).unwrap();
    std::fs::write(proj2.join(".pled").join("memory.md"), "- proj note 1\n").unwrap();
    let loaded_proj = load_memory(&proj2, Some(&home2), 8000).unwrap();
    assert!(!loaded_proj.contains("# Memory (global)"));
    assert!(loaded_proj.starts_with("# Memory (project)"));
    assert!(loaded_proj.contains("- proj note 1"));
}

#[test]
fn test_load_memory_cap_drops_index_lines_first() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home_config");
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(proj.join(".pled")).unwrap();

    // 25 bullets: the first 20 are pinned, the last 5 become index lines.
    let md: String = (0..25).map(|i| format!("- global line {i}\n")).collect();
    std::fs::write(home.join("memory.md"), md).unwrap();

    let full = load_memory(&proj, Some(&home), 8000).unwrap();
    assert!(full.contains("global line 0 ("));
    assert!(full.contains("Recent (index only)"));
    assert!(full.contains("global line 24"));
    assert!(!full.contains("more memories omitted"));

    // Same store, same text: byte-identical (prompt-cache friendly).
    assert_eq!(full, load_memory(&proj, Some(&home), 8000).unwrap());

    let capped = load_memory(&proj, Some(&home), 700).unwrap();
    assert!(capped.chars().count() <= 700);
    assert!(capped.contains("more memories omitted"));
    assert!(!capped.contains("Recent (index only)"));
    assert!(capped.contains("global line 0 ("));

    let tight = load_memory(&proj, Some(&home), 50).unwrap();
    assert!(tight.chars().count() <= 50);
    assert!(load_memory(&proj, Some(&home), 0).is_none());
}

#[test]
fn test_configured_memory_cap_is_char_boundary_safe() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home_config");
    let proj = tmp.path().join("proj");
    let proj_pled = proj.join(".pled");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&proj_pled).unwrap();

    // Multi-byte characters (Cyrillic, emoji, accents) to verify character boundary safety
    let global_text = "- Привет мир: старая глобальная запись ✨ 🦀 12345\n".repeat(10);
    let proj_text = "- Проектная заметка: свежие данные важные для работы 🎯\n";
    std::fs::write(home.join("memory.md"), &global_text).unwrap();
    std::fs::write(proj_pled.join("memory.md"), proj_text).unwrap();

    let untruncated = load_memory(&proj, Some(&home), 8000).unwrap();
    assert!(!untruncated.contains("more memories omitted"));
    assert!(untruncated.contains("🎯"));

    for cap in [30usize, 120, 400] {
        let truncated = load_memory(&proj, Some(&home), cap).unwrap();
        assert!(
            truncated.chars().count() <= cap,
            "length {} must be <= cap {cap}",
            truncated.chars().count()
        );
        assert!(!truncated.is_empty());
    }
}

#[test]
fn test_load_instructions_appends_memory() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home_config");
    let proj = tmp.path().join("proj");
    let proj_pled = proj.join(".pled");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&proj_pled).unwrap();

    std::fs::write(proj.join("AGENTS.md"), "instruction content").unwrap();
    std::fs::write(home.join("memory.md"), "- remember global").unwrap();
    std::fs::write(proj_pled.join("memory.md"), "- remember project").unwrap();

    let loaded = load_instructions(&proj, Some(&home), 10_000).unwrap();
    assert!(loaded.contains("instruction content"));
    assert!(loaded.contains("# Memory (global)"));
    assert!(loaded.contains("- remember global"));
    assert!(loaded.contains("# Memory (project)"));
    assert!(loaded.contains("- remember project"));

    let pos_instr = loaded.find("instruction content").unwrap();
    let pos_global = loaded.find("# Memory (global)").unwrap();
    let pos_proj = loaded.find("# Memory (project)").unwrap();

    assert!(pos_instr < pos_global);
    assert!(pos_global < pos_proj);
}

#[test]
fn test_prompt_prefix_byte_identical_across_steps_of_turn() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home_config");
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&proj).unwrap();

    // Create initial git HEAD and instructions
    let git_dir = proj.join(".git");
    std::fs::create_dir_all(&git_dir).unwrap();
    std::fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    std::fs::write(proj.join("AGENTS.md"), "Initial instructions v1").unwrap();

    // Step 1: Turn start initializes TurnPromptCache
    let turn_cache = TurnPromptCache::new(&proj, Some(&home), 32_000, 8_000);

    let dyn_ctx_step1 = DynamicContext {
        instructions: turn_cache.instructions.as_deref(),
        is_subagent: false,
        skills: &pled_harness_skills::SkillListing::default(),
        skills_enabled: false,
        agent_kinds: None,
        mcp_index: None,
        tools: &[],
        provider: native_provider(),
        edit: pled_harness_types::EditFormat::StrReplace,
    };
    let step1_prompt = system_dynamic(&dyn_ctx_step1);
    let env =
        |cache: &TurnPromptCache| environment(&proj, cache.git_branch.as_deref(), &cache.date);
    assert!(env(&turn_cache).contains("Git branch: main"));
    assert!(
        !step1_prompt.contains("Git branch"),
        "the environment is not in it"
    );
    assert!(step1_prompt.contains("Initial instructions v1"));

    // Mid-turn mutation: a tool or external process modifies .git/HEAD and AGENTS.md
    std::fs::write(git_dir.join("HEAD"), "ref: refs/heads/feature-branch\n").unwrap();
    std::fs::write(proj.join("AGENTS.md"), "Modified instructions v2").unwrap();

    // Step 2: During the same turn, reusing turn_cache
    let dyn_ctx_step2 = DynamicContext {
        instructions: turn_cache.instructions.as_deref(),
        is_subagent: false,
        skills: &pled_harness_skills::SkillListing::default(),
        skills_enabled: false,
        agent_kinds: None,
        mcp_index: None,
        tools: &[],
        provider: native_provider(),
        edit: pled_harness_types::EditFormat::StrReplace,
    };
    let step2_prompt = system_dynamic(&dyn_ctx_step2);

    // PROOF: Prompt prefix is byte-identical across two steps of one turn!
    assert_eq!(
        step1_prompt.as_bytes(),
        step2_prompt.as_bytes(),
        "prompt prefix must be byte-identical across steps of the same turn"
    );

    // Next turn start: cache invalidation point recomputes fresh values
    let next_turn_cache = TurnPromptCache::new(&proj, Some(&home), 32_000, 8_000);
    let dyn_ctx_next_turn = DynamicContext {
        instructions: next_turn_cache.instructions.as_deref(),
        is_subagent: false,
        skills: &pled_harness_skills::SkillListing::default(),
        skills_enabled: false,
        agent_kinds: None,
        mcp_index: None,
        tools: &[],
        provider: native_provider(),
        edit: pled_harness_types::EditFormat::StrReplace,
    };
    let next_turn_prompt = system_dynamic(&dyn_ctx_next_turn);
    assert!(env(&turn_cache).contains("Git branch: main"), "frozen");
    assert!(env(&next_turn_cache).contains("Git branch: feature-branch"));
    assert!(next_turn_prompt.contains("Modified instructions v2"));
    assert_ne!(step1_prompt.as_bytes(), next_turn_prompt.as_bytes());
}

#[test]
fn bundled_skills_alone_add_no_skills_section_to_the_prompt() {
    let bundled = pled_harness_skills::SkillRegistry::bundled();
    let listing = bundled.listing(pled_harness_skills::ListingLimits {
        budget_tokens: 600,
        max_listed: 20,
        auto_pinned: 3,
    });
    assert!(listing.is_empty(), "{listing:?}");
    let tools = [tool("skill", ""), tool("skill_search", "")];
    let out = system_dynamic(&DynamicContext {
        skills: &listing,
        skills_enabled: true,
        ..tools_ctx(&tools, false)
    });
    assert!(!out.contains("## Skills"), "{out}");
    assert!(!out.contains("office-documents"), "{out}");
    // Still reachable through search.
    assert!(
        bundled
            .search("docx xlsx pptx", 3)
            .iter()
            .any(|hit| hit.name == "office-documents")
    );
}

#[test]
fn test_system_dynamic_skills_section() {
    let listing = pled_harness_skills::SkillListing {
        entries: vec![
            pled_harness_skills::ListedSkill {
                name: "skill-a".to_string(),
                description: "Description for skill A".to_string(),
            },
            pled_harness_skills::ListedSkill {
                name: "skill-b".to_string(),
                description: "Description for skill B".to_string(),
            },
        ],
        hidden: 7,
    };
    let ctx = |skills: &pled_harness_skills::SkillListing, enabled, tools: &[ToolDefinition]| {
        system_dynamic(&DynamicContext {
            skills,
            skills_enabled: enabled,
            ..tools_ctx(tools, false)
        })
    };
    let both = [tool("skill", ""), tool("skill_search", "")];
    let dispatch = pled_harness_tools::builtin::lazy::dispatcher_definition;

    // 1. Pinned entries, then the pointer to `skill_search` for the rest.
    let out = ctx(&listing, true, &both);
    assert!(out.contains("## Skills\n- skill-a: Description for skill A\n"));
    assert!(out.contains("- skill-b: Description for skill B\n"));
    assert!(out.contains("7 more skills"));
    assert!(out.contains("`skill_search`"));

    // 2. Skills disabled -> emits NOTHING about skills
    let out_disabled = ctx(&listing, false, &both);
    assert!(!out_disabled.contains("## Skills"));
    assert!(!out_disabled.contains("skill-a"));

    // 3. Nothing listed and nothing hidden -> emits NOTHING about skills
    let out_empty = ctx(&pled_harness_skills::SkillListing::default(), true, &both);
    assert!(!out_empty.contains("## Skills"));

    // 4. Nothing pinned, but skills exist: the section still says how to find them.
    let only_hidden = pled_harness_skills::SkillListing {
        entries: Vec::new(),
        hidden: 3,
    };
    assert!(ctx(&only_hidden, true, &both).contains("## Skills\n3 more skills"));
    assert_eq!(ctx(&listing, true, &[dispatch(&both)]), out);
    assert_eq!(
        ctx(&listing, true, &[both[0].clone(), dispatch(&both[1..])]),
        out
    );
    for tools in [
        vec![],
        vec![both[1].clone()],
        vec![dispatch(&both[1..])],
        vec![dispatch(&[tool("other", "Use skill and skill_search.")])],
    ] {
        assert!(!ctx(&listing, true, &tools).contains("## Skills"));
    }
    for tools in [both[..1].to_vec(), vec![dispatch(&both[..1])]] {
        let pins = ctx(&listing, true, &tools);
        assert!(pins.contains("skill-a") && !pins.contains("skill_search"));
        assert!(!ctx(&only_hidden, true, &tools).contains("## Skills"));
    }
}

#[tokio::test]
async fn fusion_planner_does_not_inherit_the_implementers_skill_listing() {
    use pled_harness_tools::builtin::{SkillSearchTool, SkillTool, read::ReadTool};

    let harness = crate::rpc::harness::Harness::new().await;
    let agent = harness.main();
    let registry = pled_harness_tools::ToolRegistry::new()
        .with(Arc::new(ReadTool))
        .with(Arc::new(SkillTool::default()))
        .with(Arc::new(SkillSearchTool::new(Arc::default())))
        .with_lazy(lazy_tools(pled_harness_types::PromptVariant::Full));
    let implementer = registry.definitions();
    *agent.tools.write().unwrap() = registry;
    let planner = crate::fusion::planner_tool_definitions(&agent);
    let listing = pled_harness_skills::SkillListing {
        entries: vec![],
        hidden: 1,
    };
    let render = |tools: &[ToolDefinition]| {
        system_dynamic(&DynamicContext {
            skills: &listing,
            skills_enabled: true,
            ..tools_ctx(tools, false)
        })
    };
    assert!(render(&implementer).contains("`skill_search`"));
    assert!(!render(&planner).contains("## Skills"));
}

fn shared_opts(home: &Path) -> PromptOpts {
    PromptOpts {
        home_config: Some(home.to_path_buf()),
        instructions_cap_chars: 32_000,
        memory_cap_chars: 0,
        sources: InstructionSources::default(),
    }
}

#[tokio::test]
async fn shared_cache_is_one_arc_until_main_turn_or_ttl() {
    use std::time::{Duration, Instant};
    let tmp = tempfile::tempdir().unwrap();
    let proj = tmp.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(proj.join("AGENTS.md"), "v1").unwrap();
    let opts = shared_opts(&tmp.path().join("home"));
    let cache = shared::SharedPromptCache::new();
    let t0 = Instant::now();

    let a = cache.resolve(&proj, opts.clone(), false, t0).await;
    let b = cache.resolve(&proj, opts.clone(), false, t0).await;
    assert!(Arc::ptr_eq(&a, &b), "two subagents share one cache");

    // Edits stay invisible until a main turn start...
    std::fs::write(proj.join("AGENTS.md"), "v2").unwrap();
    let c = cache.resolve(&proj, opts.clone(), false, t0).await;
    assert!(Arc::ptr_eq(&a, &c));
    // ...which invalidates and rebuilds.
    let m = cache.resolve(&proj, opts.clone(), true, t0).await;
    assert!(!Arc::ptr_eq(&a, &m));
    assert!(m.instructions.as_deref().unwrap_or("").contains("v2"));
    let d = cache.resolve(&proj, opts.clone(), false, t0).await;
    assert!(Arc::ptr_eq(&m, &d));

    // TTL: refreshed after 5 s.
    std::fs::write(proj.join("AGENTS.md"), "v3").unwrap();
    let late = t0 + shared::TTL + Duration::from_millis(1);
    let e = cache.resolve(&proj, opts, false, late).await;
    assert!(!Arc::ptr_eq(&d, &e));
    assert!(e.instructions.as_deref().unwrap_or("").contains("v3"));
}

#[tokio::test]
async fn shared_cache_is_capped() {
    let tmp = tempfile::tempdir().unwrap();
    let opts = shared_opts(&tmp.path().join("home"));
    let cache = shared::SharedPromptCache::new();
    let now = std::time::Instant::now();
    let mut first = None;
    for i in 0..(shared::MAX_CWDS + 4) {
        let dir = tmp.path().join(format!("p{i}"));
        std::fs::create_dir_all(&dir).unwrap();
        let v = cache.resolve(&dir, opts.clone(), false, now).await;
        if i == 0 {
            first = Some((dir, v));
        }
    }
    let (dir, v) = first.unwrap();
    let again = cache.resolve(&dir, opts, false, now).await;
    assert!(!Arc::ptr_eq(&v, &again), "oldest entry was evicted");
}

#[test]
fn dynamic_prompt_carries_neither_plan_nor_mode() {
    // They change within a session; here they would rewrite the prefix in front of the
    // whole history. They arrive as `<state_update>` messages instead (`state_update`),
    // and so does the environment: the working directory and the date.
    for is_subagent in [false, true] {
        let out = system_dynamic(&tools_ctx(&[], is_subagent));
        assert!(!out.contains("Mode:"), "{out}");
        assert!(!out.contains("Plan Summary"), "{out}");
        assert!(!out.contains("Working directory"), "{out}");
        assert!(!out.contains("Date:"), "{out}");
    }
}

#[test]
fn static_prompt_names_the_state_update_and_the_default_mode() {
    let text = system_static(pled_harness_types::PromptVariant::Full);
    assert!(text.contains("`<state_update>`"));
    assert!(text.contains("it is `build`"));
}

static NO_SKILLS: pled_harness_skills::SkillListing = pled_harness_skills::SkillListing {
    entries: Vec::new(),
    hidden: 0,
};

pub(super) fn tools_ctx(tools: &[ToolDefinition], is_subagent: bool) -> DynamicContext<'_> {
    DynamicContext {
        instructions: None,
        is_subagent,
        skills: &NO_SKILLS,
        skills_enabled: false,
        agent_kinds: None,
        mcp_index: None,
        tools,
        provider: native_provider(),
        edit: pled_harness_types::EditFormat::StrReplace,
    }
}

/// A provider that sends native tool names on the wire.
pub(super) fn native_provider() -> &'static pled_harness_provider::mock::MockProvider {
    static NATIVE: std::sync::LazyLock<pled_harness_provider::mock::MockProvider> =
        std::sync::LazyLock::new(|| pled_harness_provider::mock::MockProvider::new("mock"));
    &NATIVE
}

pub(super) fn tool(name: &str, description: &str) -> ToolDefinition {
    ToolDefinition {
        name: name.to_string(),
        description: description.to_string(),
        input_schema: serde_json::json!({"type": "object"}),
    }
}

pub(super) fn builtin_definitions() -> Vec<ToolDefinition> {
    pled_harness_tools::builtin::builtin_tools(&pled_harness_types::WebConfig::default())
        .definitions()
}

/// The request's tool definitions are the inventory: the prompt does not copy them.
#[test]
fn the_dynamic_prompt_carries_no_tool_inventory() {
    let defs = builtin_definitions();
    for is_subagent in [false, true] {
        let out = system_dynamic(&tools_ctx(&defs, is_subagent));
        assert!(!out.contains("## Tools"), "{out}");
        assert!(!out.contains("- read: "), "{out}");
    }
}

/// The role text names the channel tools only when the subagent has them: a
/// narrowed tool set must not be told to call a tool it was not given.
#[test]
fn subagent_role_mentions_only_the_channel_tools_it_has() {
    let role_of = |out: &str| -> String {
        out.split("## Subagent Role\n")
            .nth(1)
            .and_then(|rest| rest.split("\n\n").next())
            .expect("a role section")
            .to_string()
    };

    let full = vec![tool("ask_parent", "Ask."), tool("report_status", "Report.")];
    let role = role_of(&system_dynamic(&tools_ctx(&full, true)));
    assert!(role.contains("`ask_parent`"), "{role}");
    assert!(role.contains("`report_status`"), "{role}");
    assert!(role.contains("<orchestrator_message>"), "{role}");

    let narrow = vec![tool("read", "Read.")];
    let role = role_of(&system_dynamic(&tools_ctx(&narrow, true)));
    assert!(!role.contains("ask_parent"), "{role}");
    assert!(!role.contains("report_status"), "{role}");
    assert!(role.contains("<orchestrator_message>"), "{role}");
}

#[test]
fn prompt_is_byte_stable_while_the_tool_set_is_unchanged() {
    let first = builtin_definitions();
    let second = builtin_definitions();
    let a = system_dynamic(&tools_ctx(&first, false));
    let b = system_dynamic(&tools_ctx(&second, false));
    assert_eq!(a.as_bytes(), b.as_bytes());
}

#[test]
fn the_subagent_role_names_channel_tools_as_the_provider_sends_them() {
    use pled_harness_provider::Provider;

    let defs = vec![tool("report_status", "Report."), tool("read", "Read.")];

    /// Sends tool names capitalised on the wire, like a provider that renames them.
    struct Renaming;

    #[async_trait::async_trait]
    impl Provider for Renaming {
        fn id(&self) -> &str {
            "renaming"
        }

        async fn complete(
            &self,
            _req: pled_harness_provider::CompletionRequest,
        ) -> Result<pled_harness_provider::EventStream, pled_harness_provider::ProviderError>
        {
            Err(pled_harness_provider::ProviderError::Cancelled)
        }

        async fn list_models(
            &self,
        ) -> Result<Vec<pled_harness_types::ModelInfo>, pled_harness_provider::ProviderError>
        {
            Ok(Vec::new())
        }

        fn model_info(&self, _model: &str) -> pled_harness_types::ModelInfo {
            pled_harness_types::ModelInfo::default()
        }

        fn wire_tool_name<'a>(&self, name: &'a str) -> std::borrow::Cow<'a, str> {
            let mut chars = name.chars();
            let head = chars.next().map(|c| c.to_ascii_uppercase());
            std::borrow::Cow::Owned(head.into_iter().chain(chars).collect())
        }
    }

    let renaming = Renaming;
    let native = system_dynamic(&tools_ctx(&defs, true));
    assert!(native.contains("`report_status`"), "{native}");
    let mut ctx = tools_ctx(&defs, true);
    ctx.provider = &renaming;
    let out = system_dynamic(&ctx);
    assert!(out.contains("`Report_status`"), "{out}");
    assert!(!out.contains("`report_status`"), "{out}");
}

#[test]
fn one_bloated_instruction_file_cannot_crowd_out_the_others() {
    let tmp = tempfile::tempdir().unwrap();
    let parent = tmp.path().join("parent");
    let child = parent.join("child");
    std::fs::create_dir_all(&child).unwrap();
    // 40 000 chars: head and tail marked so the cut is visible.
    let bloated = format!("HEAD-MARK{}TAIL-MARK", "b".repeat(40_000));
    std::fs::write(parent.join("AGENTS.md"), &bloated).unwrap();
    std::fs::write(child.join("CLAUDE.md"), "SMALL FILE RULE").unwrap();

    let loaded = load_instructions_with_options(&child, None, 32_000, 0, &with_claude()).unwrap();

    assert!(
        loaded.contains("SMALL FILE RULE"),
        "the second file survives intact"
    );
    assert!(loaded.contains("HEAD-MARK") && loaded.contains("TAIL-MARK"));
    assert!(loaded.contains("characters truncated"), "the cut is marked");
    let bloated_part = loaded.split("SMALL FILE RULE").next().unwrap();
    assert!(
        bloated_part.chars().count() < INSTRUCTION_FILE_CAP_CHARS + 600,
        "the big file is held to its own cap, not to what is left of the total: {}",
        bloated_part.chars().count()
    );
}

#[test]
fn the_combined_instructions_still_obey_the_total_cap() {
    let tmp = tempfile::tempdir().unwrap();
    let parent = tmp.path().join("parent");
    let child = parent.join("child");
    std::fs::create_dir_all(&child).unwrap();
    for (dir, name) in [
        (&parent, "AGENTS.md"),
        (&parent, "PLED.md"),
        (&child, "CLAUDE.md"),
    ] {
        std::fs::write(dir.join(name), "x".repeat(15_000)).unwrap();
    }
    let loaded = load_instructions_with_options(&child, None, 20_000, 0, &with_claude()).unwrap();
    assert!(
        loaded.chars().count() <= 20_000 + 100,
        "{}",
        loaded.chars().count()
    );
}

#[test]
fn instruction_sources_drop_paths_and_repeats() {
    let context = pled_harness_types::ContextConfig {
        instruction_files: [
            "AGENTS.md",
            "../secret.md",
            "a/b.md",
            "AGENTS.md",
            "CLAUDE.md",
            "",
        ]
        .map(String::from)
        .to_vec(),
        ..Default::default()
    };
    let sources = InstructionSources::from_config(&context);
    assert_eq!(sources.names, ["AGENTS.md", "CLAUDE.md"]);
    assert!(!sources.foreign, "foreign discovery is off by default");
}

#[test]
fn an_empty_name_list_loads_no_instruction_file() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("AGENTS.md"), "rules").unwrap();
    let none = InstructionSources {
        names: Vec::new(),
        foreign: false,
    };
    assert_eq!(
        load_instructions_with_options(tmp.path(), None, 1_000, 0, &none),
        None
    );
}

#[test]
fn foreign_files_still_load_when_asked() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join(".windsurfrules"), "WINDSURF RULE").unwrap();
    let default =
        load_instructions_with_options(tmp.path(), None, 10_000, 0, &InstructionSources::default());
    assert_eq!(default, None);
    let foreign = InstructionSources {
        foreign: true,
        ..InstructionSources::default()
    };
    let loaded = load_instructions_with_options(tmp.path(), None, 10_000, 0, &foreign).unwrap();
    assert!(loaded.contains("WINDSURF RULE"));
}

#[test]
fn editing_section_follows_the_edit_format() {
    use pled_harness_types::EditFormat;
    let render = |edit| {
        let mut ctx = tools_ctx(&[], false);
        ctx.edit = edit;
        system_dynamic(&ctx)
    };
    assert!(!render(EditFormat::StrReplace).contains("## Editing"));
    assert!(render(EditFormat::StrReplaceThenWholeFile).contains("rewrite it whole with `write`"));
    assert!(render(EditFormat::WholeFileUnder { lines: 150 }).contains("under 150 lines"));
    assert!(render(EditFormat::WholeFile).contains("partial edits are not available"));
}
