//! Tests for `hooks`: matcher semantics, exit-code handling, timeout fail-open,
//! env/stdin plumbing, and the detached lifecycle events.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, RwLock};

use pled_harness_types::{AgentId, AgentInfo, Config, Event, HookRule, ModelRoute, TranscriptKind};

use super::*;

fn rule(matcher: &str, command: &str, timeout_secs: u64) -> HookRule {
    HookRule {
        matcher: matcher.to_string(),
        command: command.to_string(),
        timeout_secs,
    }
}

/// A hook command for the shell hooks run in: `sh` on Unix, `cmd.exe` on Windows.
fn shell(unix: &'static str, windows: &'static str) -> &'static str {
    if cfg!(windows) { windows } else { unix }
}

/// A hook that runs until it is killed.
fn sleep_30() -> &'static str {
    shell("sleep 30", "ping -n 31 127.0.0.1 >nul")
}

fn ctx(tool: Option<&str>) -> HookCtx {
    HookCtx {
        event: PRE_TOOL_USE,
        tool: tool.map(str::to_string),
        session_id: "test-session".to_string(),
        cwd: std::env::temp_dir(),
        input: Some(serde_json::json!({"command": "ls"})),
        output: None,
        extra: None,
    }
}

/// Smallest live `Session` a hook can run against (store in memory, spool in
/// the temp dir the caller keeps alive).
fn test_session(config: Config) -> (tempfile::TempDir, Arc<Session>, Arc<Agent>) {
    let temp = tempfile::tempdir().unwrap();
    let id = pled_harness_types::SessionId::generate();
    let now = pled_harness_types::now_ms();
    let route = ModelRoute {
        provider: "mock".into(),
        model: "mock-model".into(),
    };
    let meta = pled_harness_types::SessionMeta {
        created_at_ms: now,
        updated_at_ms: now,
        effort: pled_harness_types::Effort::Medium,
        mode: pled_harness_types::Mode::Build,
        ..pled_harness_types::SessionMeta::new(id.clone(), temp.path().to_path_buf(), route.clone())
    };
    let info = AgentInfo {
        id: AgentId::main(),
        name: "main".to_string(),
        kind: pled_harness_types::AgentKind::Main,
        status: pled_harness_types::AgentStatus::Idle,
        activity: None,
        started_at_ms: now,
        finished_at_ms: None,
        tokens_in: 0,
        tokens_out: 0,
        model: route,
        effort: pled_harness_types::Effort::Medium,
        parent: None,
        summary: None,
        error: None,
    };
    let tools = pled_harness_tools::ToolRegistry::new();
    let agent = Arc::new(Agent::new(
        AgentId::main(),
        info,
        crate::agent::History::default(),
        tools.clone(),
        200,
        None,
    ));
    let mut agents = BTreeMap::new();
    agents.insert(AgentId::main(), agent.clone());
    let session = Arc::new(Session {
        id,
        meta: RwLock::new(meta),
        agents: RwLock::new(agents),
        agent_aliases: std::sync::Mutex::new(HashMap::new()),
        plan: RwLock::new(pled_harness_types::Plan::default()),
        usage: RwLock::new(pled_harness_types::UsageTotals::default()),
        permissions: crate::permissions::PermissionState::default(),
        questions: crate::questions::QuestionState::default(),
        events: crate::transcript::EventSink::new(),
        tasks: pled_harness_exec::TaskManager::new(
            temp.path().join("spool"),
            pled_harness_types::ExecConfig::default(),
        ),
        git_mark: Default::default(),
        fusion_team: Default::default(),
        plan_write: Default::default(),
        meta_write: Default::default(),
        uploads_root: None,
        store: pled_harness_store::Store::open_in_memory().unwrap(),
        submit_lock: tokio::sync::Mutex::new(()),
        closed: std::sync::atomic::AtomicBool::new(false),
        beginner_mode: std::sync::atomic::AtomicBool::new(false),
        recovery_admissions: std::sync::Mutex::new(VecDeque::new()),
        config: Arc::new(config),
        providers: Arc::new(pled_harness_provider::ProviderRegistry::empty()),
        tools: RwLock::new(tools),
        mcp: pled_harness_mcp::McpPool::new(Default::default(), None, None),
        plugins: Arc::new(pled_harness_plugin::PluginHost::new()),
        app_version: "test".to_string(),
        skills: pled_harness_skills::SkillOverlay::default(),
        scheduler: crate::schedule::Scheduler::new(),
        model_flags: RwLock::new(HashMap::new()),
        global_events: crate::transcript::EventSink::new(),
        idle_watch: crate::core::IdleWatch::default(),
        ledger: crate::ledger::FileLedger::new(),
        settings_lock: tokio::sync::Mutex::new(()),
        efforts_cache: Default::default(),
    });
    (temp, session, agent)
}

#[test]
fn matcher_catch_all_and_regex() {
    assert!(matcher_matches("", "bash"));
    assert!(matcher_matches(".*", "bash"));
    assert!(matcher_matches("  ", "bash"));
    assert!(matcher_matches("bash", "bash"));
    assert!(matcher_matches("^ba", "bash"));
    assert!(matcher_matches("bash|edit", "edit"));
    assert!(!matcher_matches("edit", "bash"));
    // An invalid regex fails open: it matches nothing rather than everything.
    assert!(!matcher_matches("[invalid", "bash"));
}

#[test]
fn matchers_compile_once_and_invalid_ones_are_cached_as_failures() {
    let good = "^g2-cache-(a|b)$";
    let bad = "g2-cache-[invalid";
    for _ in 0..3 {
        assert!(matcher_matches(good, "g2-cache-a"));
        assert!(!matcher_matches(bad, "g2-cache-a"));
    }
    let cache = COMPILED.lock().unwrap();
    assert!(matches!(cache.get(good), Some(Some(_))));
    // The failure is remembered (compiled and warned once), not retried.
    assert!(matches!(cache.get(bad), Some(None)));
    assert!(cache.len() <= MATCHER_CACHE_CAP);
}

#[test]
fn matching_filters_and_toolless_events() {
    let rules = vec![rule("bash", "a", 1), rule("", "b", 1)];
    assert_eq!(matching(&rules, Some("bash"), None).len(), 2);
    assert_eq!(matching(&rules, Some("edit"), None).len(), 1);
    // No tool name (session/notification events): only catch-alls run.
    assert_eq!(matching(&rules, None, None).len(), 1);
    assert_eq!(matching(&[], Some("bash"), None).len(), 0);
}

/// A hook written for `memory_write` still fires for the `memory` call that writes (and
/// only that action); `memory_read` for a recall.
#[test]
fn a_matcher_on_an_old_memory_tool_name_still_matches() {
    let rules = vec![rule("^memory_write$", "w", 1), rule("memory_read", "r", 1)];
    let write = serde_json::json!({"action": "write"});
    let recall = serde_json::json!({"action": "recall"});
    let list = serde_json::json!({"action": "list"});
    assert_eq!(matching(&rules, Some("memory"), Some(&write)).len(), 1);
    assert_eq!(matching(&rules, Some("memory"), Some(&recall)).len(), 1);
    assert_eq!(matching(&rules, Some("memory"), Some(&list)).len(), 0);
    assert_eq!(matching(&rules, Some("memory"), None).len(), 0);
    assert_eq!(matching(&rules, Some("bash"), Some(&write)).len(), 0);
}

#[tokio::test]
async fn run_rule_captures_exit_code_and_stderr() {
    let c = ctx(Some("bash"));
    match run_rule(
        &rule(
            "",
            shell("echo err-line >&2; exit 0", "echo err-line>&2 & exit 0"),
            5,
        ),
        &c,
    )
    .await
    {
        HookRun::Exited { code, stderr, .. } => {
            assert_eq!(code, 0);
            assert_eq!(stderr, "err-line");
        }
        _ => panic!("expected exit"),
    }
    match run_rule(
        &rule(
            "",
            shell("echo oops >&2; exit 7", "echo oops>&2 & exit 7"),
            5,
        ),
        &c,
    )
    .await
    {
        HookRun::Exited { code, stderr, .. } => {
            assert_eq!(code, 7);
            assert_eq!(stderr, "oops");
        }
        _ => panic!("expected exit"),
    }
}

#[tokio::test]
async fn run_rule_passes_env_and_stdin_json() {
    let c = ctx(Some("bash"));
    let run = run_rule(
        &rule(
            "",
            shell(
                "echo \"$PLED_HOOK_EVENT|$PLED_HOOK_TOOL|$PLED_HOOK_SESSION\" >&2; cat >&2",
                // `findstr "^"` copies stdin, as `cat` does.
                "echo \"%PLED_HOOK_EVENT%|%PLED_HOOK_TOOL%|%PLED_HOOK_SESSION%\">&2 & findstr \"^\" >&2",
            ),
            5,
        ),
        &c,
    )
    .await;
    match run {
        HookRun::Exited { code, stderr, .. } => {
            assert_eq!(code, 0);
            assert!(stderr.contains("pre_tool_use|bash|test-session"));
            assert!(stderr.contains("\"event\":\"pre_tool_use\""));
            assert!(stderr.contains("\"session_id\":\"test-session\""));
            assert!(stderr.contains("\"tool\":\"bash\""));
            assert!(stderr.contains("\"input\":{\"command\":\"ls\"}"));
        }
        _ => panic!("expected exit"),
    }
}

/// A guard reads `paths`, not `input.path`: `multi_edit` names its files per
/// entry, and an `edit` across files names a glob.
#[test]
fn the_stdin_payload_lists_every_file_a_call_names() {
    let mut c = ctx(Some("multi_edit"));
    c.input = Some(serde_json::json!({"files": [
        {"path": "a.rs", "ops": []},
        {"path": "b.rs", "ops": []}
    ]}));
    c.cwd = std::env::temp_dir().join("work");
    let payload = stdin_payload(&c);
    // Absolute, against the session's cwd.
    let absolute = |name: &str| c.cwd.join(name).to_string_lossy().into_owned();
    assert_eq!(
        payload["paths"],
        serde_json::json!([absolute("a.rs"), absolute("b.rs")])
    );
    assert!(payload.get("globs").is_none());

    c.input = Some(serde_json::json!({"files": "src/*.rs", "old_string": "a", "new_string": "b"}));
    let payload = stdin_payload(&c);
    assert_eq!(payload["globs"], serde_json::json!(["src/*.rs"]));
    assert_eq!(payload["paths"], serde_json::json!([]));

    c.input = None;
    assert!(stdin_payload(&c).get("paths").is_none());
}

#[tokio::test]
async fn run_rule_timeout_kills() {
    let c = ctx(Some("bash"));
    let start = std::time::Instant::now();
    let run = run_rule(&rule("", sleep_30(), 1), &c).await;
    assert!(matches!(run, HookRun::TimedOut { timeout_secs: 1 }));
    assert!(start.elapsed() < Duration::from_secs(10));
}

#[tokio::test]
async fn run_rule_spawn_failure() {
    let mut c = ctx(Some("bash"));
    c.cwd = PathBuf::from("/nonexistent-dir-pled-hooks-test");
    let run = run_rule(&rule("", "true", 5), &c).await;
    assert!(matches!(run, HookRun::Failed(_)));
}

#[tokio::test]
async fn pre_exit_zero_allows() {
    let c = ctx(Some("bash"));
    let (decision, warnings) = eval_pre(&[rule("", "exit 0", 5)], "bash", &c).await;
    assert!(matches!(decision, PreToolDecision::Allow));
    assert!(warnings.is_empty());
}

#[tokio::test]
async fn pre_empty_rules_allow() {
    let c = ctx(Some("bash"));
    let (decision, warnings) = eval_pre(&[], "bash", &c).await;
    assert!(matches!(decision, PreToolDecision::Allow));
    assert!(warnings.is_empty());
}

#[tokio::test]
async fn pre_exit_two_blocks_with_stderr() {
    let c = ctx(Some("bash"));
    let (decision, _) = eval_pre(
        &[rule(
            "",
            shell("echo no-way >&2; exit 2", "echo no-way>&2 & exit 2"),
            5,
        )],
        "bash",
        &c,
    )
    .await;
    match decision {
        PreToolDecision::Block(reason) => assert_eq!(reason, "no-way"),
        PreToolDecision::Allow => panic!("expected block"),
    }
}

#[tokio::test]
async fn pre_exit_two_without_stderr_uses_fallback() {
    let c = ctx(Some("bash"));
    let (decision, _) = eval_pre(&[rule("", "exit 2", 5)], "bash", &c).await;
    match decision {
        PreToolDecision::Block(reason) => assert!(reason.contains("exit 2")),
        PreToolDecision::Allow => panic!("expected block"),
    }
}

#[tokio::test]
async fn pre_nonzero_warns_and_allows() {
    let c = ctx(Some("bash"));
    let (decision, warnings) = eval_pre(
        &[rule(
            "",
            shell("echo bad-input >&2; exit 1", "echo bad-input>&2 & exit 1"),
            5,
        )],
        "bash",
        &c,
    )
    .await;
    assert!(matches!(decision, PreToolDecision::Allow));
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains("bad-input"));
    assert!(warnings[0].contains("call allowed"));
}

#[tokio::test]
async fn pre_timeout_is_fail_open() {
    let c = ctx(Some("bash"));
    let (decision, warnings) = eval_pre(&[rule("", sleep_30(), 1)], "bash", &c).await;
    assert!(matches!(decision, PreToolDecision::Allow));
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains("timed out"));
}

#[tokio::test]
async fn pre_nonmatching_rule_never_runs() {
    let c = ctx(Some("bash"));
    // `exit 2` would block if the rule ran.
    let (decision, warnings) = eval_pre(&[rule("edit", "exit 2", 5)], "bash", &c).await;
    assert!(matches!(decision, PreToolDecision::Allow));
    assert!(warnings.is_empty());
}

#[tokio::test]
async fn post_nonzero_warns_and_never_blocks() {
    let c = ctx(Some("bash"));
    // Exit code 2 has no special meaning post-call: it is just a warning.
    let warnings = eval_post(
        &[rule(
            "",
            shell("echo late >&2; exit 2", "echo late>&2 & exit 2"),
            5,
        )],
        "bash",
        &c,
    )
    .await;
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains("late"));
}

#[tokio::test]
async fn pre_tool_use_emits_notice_and_blocks() {
    let mut config = Config::default();
    config.hooks.pre_tool_use = vec![
        rule(
            "",
            shell("echo warn-me >&2; exit 1", "echo warn-me>&2 & exit 1"),
            5,
        ),
        rule(
            "",
            shell("echo stop >&2; exit 2", "echo stop>&2 & exit 2"),
            5,
        ),
    ];
    let (_tmp, session, agent) = test_session(config);
    let mut rx = session.events.subscribe();
    let decision = pre_tool_use(&session, &agent, "bash", &serde_json::json!({})).await;
    match decision {
        PreToolDecision::Block(reason) => assert_eq!(reason, "stop"),
        PreToolDecision::Allow => panic!("expected block"),
    }
    let (_, event) = rx.try_recv().unwrap();
    match event {
        Event::ItemAdded(item) => match item.kind {
            TranscriptKind::Notice { level, text } => {
                assert_eq!(level, pled_harness_types::ToastLevel::Warn);
                assert!(text.contains("warn-me"));
            }
            other => panic!("expected notice, got {other:?}"),
        },
        other => panic!("expected ItemAdded, got {other:?}"),
    }
}

/// The detached hooks own the last session references and therefore the last event sender.
async fn wait_for_hooks(session: Arc<Session>) {
    let mut events = session.events.subscribe();
    drop(session);
    let result = tokio::time::timeout(Duration::from_secs(10), events.recv())
        .await
        .expect("detached hooks did not finish");
    assert!(
        matches!(
            result,
            Err(tokio::sync::broadcast::error::RecvError::Closed)
        ),
        "{result:?}"
    );
}

fn marker_text(path: &std::path::Path) -> String {
    // `cmd.exe`'s `echo` ends a line with CRLF.
    std::fs::read_to_string(path).unwrap().replace("\r\n", "\n")
}

#[tokio::test]
async fn session_start_fires_once_per_session() {
    let mut config = Config::default();
    config.hooks.session_start = vec![rule(
        "",
        shell(
            "echo hi >> \"$PLED_HOOK_CWD/started\"",
            "echo hi>>\"%PLED_HOOK_CWD%\\started\"",
        ),
        5,
    )];
    let (_tmp, session, agent) = test_session(config);
    let marker = session.meta().cwd.join("started");

    session_start(&session, &agent);
    session_start(&session, &agent);

    wait_for_hooks(session).await;
    assert_eq!(marker_text(&marker), "hi\n");
}

#[tokio::test]
async fn session_end_and_notification_fire_detached() {
    let mut config = Config::default();
    config.hooks.session_end = vec![rule(
        "",
        shell(
            "echo bye > \"$PLED_HOOK_CWD/ended\"",
            "echo bye>\"%PLED_HOOK_CWD%\\ended\"",
        ),
        5,
    )];
    config.hooks.notification = vec![
        rule(
            "",
            shell(
                "echo note > \"$PLED_HOOK_CWD/noted\"",
                "echo note>\"%PLED_HOOK_CWD%\\noted\"",
            ),
            5,
        ),
        rule(
            "zzz-nomatch",
            shell(
                "echo no > \"$PLED_HOOK_CWD/skipped\"",
                "echo no>\"%PLED_HOOK_CWD%\\skipped\"",
            ),
            5,
        ),
    ];
    let (_tmp, session, _agent) = test_session(config);
    let cwd = session.meta().cwd;

    session_end(&session);
    notification(&session, &AgentId::main(), Some("bash".to_string()));

    wait_for_hooks(session).await;
    assert_eq!(marker_text(&cwd.join("ended")), "bye\n");
    assert_eq!(marker_text(&cwd.join("noted")), "note\n");
    assert!(!cwd.join("skipped").exists());
}

#[test]
fn read_only_bash_commands_skip_the_ledger_refresh() {
    use serde_json::json;
    assert!(!refresh_needed(&json!({"command": "ls -la | wc -l"})));
    assert!(!refresh_needed(&json!({"command": "git status"})));
    assert!(refresh_needed(&json!({"command": "sed -i s/a/b/ f.txt"})));
    assert!(refresh_needed(&json!({"command": "echo x > f.txt"})));
    assert!(refresh_needed(&json!({})));
}

#[test]
fn hooks_config_accepts_turn_end_alias_for_stop() {
    let cfg: pled_harness_types::HooksConfig = serde_json::from_str(
        r#"{"turn_end":[{"matcher":"","command":"echo done","timeout_secs":5}]}"#,
    )
    .unwrap();
    assert_eq!(cfg.stop.len(), 1);
    assert_eq!(cfg.stop[0].command, "echo done");
}

#[tokio::test]
async fn stop_hook_blocks_with_continuation_and_enforces_cap() {
    let mut config = Config::default();
    config.hooks.stop = vec![rule(
        "",
        shell("echo keep-going >&2; exit 2", "echo keep-going>&2 & exit 2"),
        5,
    )];
    let (_tmp, session, agent) = test_session(config);
    session.store.upsert_session(&session.meta()).await.unwrap();
    session
        .store
        .upsert_agent(&session.id, &agent.info(), None)
        .await
        .unwrap();
    let cancel = tokio_util::sync::CancellationToken::new();
    let mut rx = session.events.subscribe();
    let mut continuations = 0u32;

    for expected in 1..=MAX_STOP_CONTINUATIONS {
        assert!(
            continue_after_stop(
                &session,
                &agent,
                "almost done",
                "completed",
                &mut continuations,
                &cancel
            )
            .await
        );
        assert_eq!(continuations, expected);
    }
    assert!(
        !continue_after_stop(
            &session,
            &agent,
            "still going",
            "completed",
            &mut continuations,
            &cancel
        )
        .await
    );
    assert_eq!(continuations, MAX_STOP_CONTINUATIONS);

    let mut saw_cap_notice = false;
    while let Ok((_, ev)) = rx.try_recv() {
        if let Event::ItemAdded(item) = ev
            && let TranscriptKind::Notice { level, text } = item.kind
            && level == pled_harness_types::ToastLevel::Warn
            && text.contains("continuation cap reached")
        {
            saw_cap_notice = true;
        }
    }
    assert!(saw_cap_notice, "expected cap warning notice");
}

#[tokio::test]
async fn stop_hook_fail_open_on_nonzero_and_passes_payload() {
    let mut config = Config::default();
    config.hooks.stop = vec![rule(
        "",
        shell(
            "cat > \"$PLED_HOOK_CWD/stop.json\"; echo warn >&2; exit 1",
            "more>\"%PLED_HOOK_CWD%\\stop.json\" & echo warn>&2 & exit 1",
        ),
        5,
    )];
    let (_tmp, session, agent) = test_session(config);
    let res = run_stop_hook(&session, &agent, "final answer", "completed", 1).await;
    assert!(res.is_none());
    let payload: serde_json::Value =
        serde_json::from_str(&marker_text(&session.meta().cwd.join("stop.json"))).unwrap();
    assert_eq!(payload["event"], STOP);
    assert_eq!(payload["last_assistant_text"], "final answer");
    assert_eq!(payload["stop_reason"], "completed");
    assert_eq!(payload["continuation_count"], 1);
}

#[tokio::test]
async fn user_prompt_submit_blocks_before_submit_lock() {
    let mut config = Config::default();
    config.hooks.user_prompt_submit = vec![rule(
        "",
        shell(
            "echo policy-deny >&2; exit 2",
            "echo policy-deny>&2 & exit 2",
        ),
        5,
    )];
    let (_tmp, session, _agent) = test_session(config);
    // Hold `submit_lock` to prove the hook runs and rejects BEFORE acquiring it.
    let _held = session.submit_lock.lock().await;
    let err = tokio::time::timeout(
        Duration::from_secs(5),
        session.submit_user_message("secret prompt".into()),
    )
    .await
    .expect("must not deadlock on submit_lock")
    .unwrap_err();
    assert!(err.to_string().contains("policy-deny"), "{err}");
}

#[tokio::test]
async fn user_prompt_submit_injects_stdout_context() {
    let mut config = Config::default();
    config.hooks.user_prompt_submit = vec![rule(
        "",
        shell("echo extra-context", "echo extra-context"),
        5,
    )];
    let (_tmp, session, _agent) = test_session(config);
    match user_prompt_submit(&session, "hello").await {
        UserPromptDecision::Allow { context } => {
            assert_eq!(context.as_deref(), Some("extra-context"));
        }
        UserPromptDecision::Block(reason) => panic!("unexpected block: {reason}"),
    }
}

#[tokio::test]
async fn pre_compact_blocks_non_overflow_but_never_blocks_overflow() {
    let mut config = Config::default();
    config.hooks.pre_compact = vec![rule(
        "",
        shell("echo nope >&2; exit 2", "echo nope>&2 & exit 2"),
        5,
    )];
    let (_tmp, session, agent) = test_session(config);
    match pre_compact(&session, &agent, "manual", false).await {
        PreCompactDecision::Block(reason) => assert_eq!(reason, "nope"),
        PreCompactDecision::Proceed { .. } => panic!("expected non-overflow block"),
    }
    match pre_compact(&session, &agent, "overflow", true).await {
        PreCompactDecision::Proceed { .. } => {}
        PreCompactDecision::Block(reason) => panic!("overflow must never block: {reason}"),
    }
}

#[tokio::test]
async fn pre_compact_pins_stdout_on_exit_zero() {
    let mut config = Config::default();
    config.hooks.pre_compact = vec![rule("", shell("echo pinned-note", "echo pinned-note"), 5)];
    let (_tmp, session, agent) = test_session(config);
    match pre_compact(&session, &agent, "auto", false).await {
        PreCompactDecision::Proceed { pinned } => assert_eq!(pinned, vec!["pinned-note"]),
        PreCompactDecision::Block(reason) => panic!("unexpected block: {reason}"),
    }
}

#[tokio::test]
async fn subagent_stop_fires_detached_with_agent_metadata() {
    let mut config = Config::default();
    config.hooks.subagent_stop = vec![rule(
        "",
        shell(
            "cat > \"$PLED_HOOK_CWD/sub.json\"",
            "more>\"%PLED_HOOK_CWD%\\sub.json\"",
        ),
        5,
    )];
    let (_tmp, session, agent) = test_session(config);
    let cwd = session.meta().cwd;
    subagent_stop(&session, &agent, "completed");
    wait_for_hooks(session).await;
    let payload: serde_json::Value =
        serde_json::from_str(&marker_text(&cwd.join("sub.json"))).unwrap();
    assert_eq!(payload["event"], SUBAGENT_STOP);
    assert_eq!(payload["agent_id"], AgentId::main().as_str());
    assert_eq!(payload["stop_reason"], "completed");
}

#[tokio::test]
async fn session_controls_enforce_limits_and_override_profile() {
    let (_tmp, session, agent) = test_session(Config::default());
    let route = session.meta().model;
    crate::profile::set_session_controls(
        &session.id,
        Some(pled_harness_types::PromptVariant::Minimal),
        Some(2),
        Some(0.5),
    );
    assert_eq!(
        session.model_profile(&route).prompt,
        pled_harness_types::PromptVariant::Minimal
    );
    assert!(session.check_limits().is_none());

    session.set_profile(Some(pled_harness_types::PromptVariant::Compact));
    assert_eq!(
        session.profile_pin(&agent).prompt,
        pled_harness_types::PromptVariant::Compact
    );

    {
        let mut u = session.usage.write().unwrap();
        u.turns = 2;
    }
    assert!(
        session
            .check_limits()
            .unwrap()
            .contains("max_turns limit (2)")
    );
    {
        let mut u = session.usage.write().unwrap();
        u.turns = 1;
        u.cost_usd = Some(0.5);
    }
    assert!(
        session
            .check_limits()
            .unwrap()
            .contains("max_budget_usd limit")
    );
    crate::profile::forget_session_controls(&session.id);
    assert!(session.check_limits().is_none());
}
