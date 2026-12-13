//! Subagent model policy tests in `SessionHost::spawn_agent_inner`:
//! default route inheritance, same-family auto-allow, restricted model denial
//! and override, cross-family/unknown prompting, and commit-point rechecks.

use std::sync::Arc;

use pled_harness_tools::{AgentSpec, ToolError, ToolHost};
use pled_harness_types::{AgentId, Config, ModelRoute, PermissionDecision};

use super::zdr::{add_main_agent, await_pending_permission, new_session_with_config};
use crate::host::SessionHost;
use crate::permissions::PermissionState;
use crate::session::Session;

fn route(provider: &str, model: &str) -> ModelRoute {
    ModelRoute::new(provider, model)
}

fn spec(model: Option<ModelRoute>) -> AgentSpec {
    AgentSpec {
        prompt: "hi".to_string(),
        name: None,
        model,
        effort: None,
        fork: false,
        tools: None,
        exclude_tools: None,
    }
}

async fn session_with(
    orchestrator: ModelRoute,
    allow_restricted: bool,
) -> (tempfile::TempDir, Arc<Session>) {
    let mut config = Config::default();
    config.agents.allow_restricted = allow_restricted;
    let (tmp, session) = new_session_with_config(config, |_| PermissionState::default());
    session
        .meta
        .write()
        .unwrap_or_else(|p| p.into_inner())
        .model = orchestrator;
    session.store.upsert_session(&session.meta()).await.unwrap();
    add_main_agent(&session);
    (tmp, session)
}

fn subagent_model(session: &Session, id: &AgentId) -> ModelRoute {
    let agents = session.agents.read().unwrap_or_else(|p| p.into_inner());
    let agent = agents.get(id).expect("spawned subagent present");
    let info = agent.info.read().unwrap_or_else(|p| p.into_inner());
    info.model.clone()
}

#[tokio::test]
async fn default_route_inherits_orchestrator_without_prompt() {
    let orch = route("antigravity", "claude-opus-5-5-high");
    let (_t, session) = session_with(orch.clone(), false).await;
    let host = SessionHost {
        session: session.clone(),
        agent: AgentId::main(),
    };

    let id = host.spawn_agent(spec(None)).await.expect("spawn succeeds");
    assert!(session.permissions.pending().is_empty());
    assert_eq!(subagent_model(&session, &id), orch);
}

#[tokio::test]
async fn same_family_models_spawn_without_prompt_across_providers() {
    let cases = [
        (
            route("antigravity", "claude-opus-5-5-high"),
            route("anthropic", "claude-sonnet-5-5-low"),
        ),
        (
            route("antigravity", "gemini-4-carbon-medium"),
            route("antigravity", "gemini-4-neon-high"),
        ),
        (
            route("antigravity", "gemini-4-carbon"),
            route("antigravity", "gemini-pro-orchestrator-argon"),
        ),
    ];

    for (orch, target) in cases {
        let (_t, session) = session_with(orch, false).await;
        let host = SessionHost {
            session: session.clone(),
            agent: AgentId::main(),
        };

        let id = host
            .spawn_agent(spec(Some(target.clone())))
            .await
            .expect("same-family spawn succeeds without prompt");
        assert!(
            session.permissions.pending().is_empty(),
            "no permission prompt expected for {target}"
        );
        assert_eq!(subagent_model(&session, &id), target);
    }
}

#[tokio::test]
async fn restricted_models_are_denied_even_in_same_family() {
    let cases = [
        (
            route("anthropic", "claude-opus-5-5"),
            Some(route("anthropic", "claude-fable-5-1")),
        ),
        (
            route("anthropic", "claude-opus-5-5"),
            Some(route("antigravity", "CLAUDE-FABLE-5")),
        ),
        (
            route("openai", "gpt-5.5"),
            Some(route("openai", "gpt-6-Astra")),
        ),
        // Inherited restricted orchestrator route is also refused by default.
        (route("anthropic", "claude-fable-5"), None),
    ];

    for (orch, requested) in cases {
        let (_t, session) = session_with(orch, false).await;
        let host = SessionHost {
            session: session.clone(),
            agent: AgentId::main(),
        };

        let err = host.spawn_agent(spec(requested)).await.unwrap_err();
        match err {
            ToolError::Denied(msg) => {
                assert!(
                    msg.contains("agents.allow_restricted"),
                    "deny message must name the setting: {msg}"
                );
            }
            other => panic!("expected Denied, got {other:?}"),
        }
        assert!(
            session.permissions.pending().is_empty(),
            "restricted model must be denied before prompting"
        );
    }
}

#[tokio::test]
async fn restricted_models_are_allowed_when_allow_restricted_is_enabled() {
    let (_t, session) = session_with(route("anthropic", "claude-opus-5-5"), true).await;
    let host = SessionHost {
        session: session.clone(),
        agent: AgentId::main(),
    };

    // Same-family restricted model: allowed without prompt when enabled.
    let target = route("anthropic", "claude-fable-5-1");
    let id = host
        .spawn_agent(spec(Some(target.clone())))
        .await
        .expect("allowed when agents.allow_restricted = true");
    assert!(session.permissions.pending().is_empty());
    assert_eq!(subagent_model(&session, &id), target);

    // Cross-family restricted model: still prompts, and succeeds if approved.
    let cross_target = route("openai", "gpt-6-astra");
    let spawn = tokio::spawn({
        let host = SessionHost {
            session: session.clone(),
            agent: AgentId::main(),
        };
        let cross_target = cross_target.clone();
        async move { host.spawn_agent(spec(Some(cross_target))).await }
    });
    let perm_id = await_pending_permission(&session).await;
    assert!(session.resolve_permission(&perm_id, PermissionDecision::AllowOnce, None));
    let id = spawn.await.unwrap().expect("approved cross-family spawn");
    assert_eq!(subagent_model(&session, &id), cross_target);
}

#[tokio::test]
async fn cross_family_and_unknown_pairs_require_permission_prompt() {
    let cases = [
        (
            route("anthropic", "claude-opus-5-5"),
            route("openai", "gpt-6.2-sol"),
        ),
        (route("devin", "swe-2-1"), route("devin", "swe-2-2")),
    ];

    for (orch, target) in cases {
        let (_t, session) = session_with(orch, false).await;

        // Approved → spawns with target.
        let spawn_ok = tokio::spawn({
            let host = SessionHost {
                session: session.clone(),
                agent: AgentId::main(),
            };
            let target = target.clone();
            async move { host.spawn_agent(spec(Some(target))).await }
        });
        let perm_id = await_pending_permission(&session).await;
        let pending = session.permissions.pending();
        assert_eq!(pending[0].tool, "agent.route");
        assert!(session.resolve_permission(&perm_id, PermissionDecision::AllowOnce, None));
        let id = spawn_ok.await.unwrap().expect("approved spawn");
        assert_eq!(subagent_model(&session, &id), target);

        // Denied → refused.
        let spawn_deny = tokio::spawn({
            let host = SessionHost {
                session: session.clone(),
                agent: AgentId::main(),
            };
            let target = target.clone();
            async move { host.spawn_agent(spec(Some(target))).await }
        });
        let perm_id = await_pending_permission(&session).await;
        assert!(session.resolve_permission(&perm_id, PermissionDecision::Deny, None));
        assert!(matches!(
            spawn_deny.await.unwrap(),
            Err(ToolError::Denied(_))
        ));
    }
}

#[tokio::test]
async fn commit_point_recheck_handles_session_route_switch() {
    // Switching from claude to gemini while approving gpt voids the decision.
    let (_t, session) = session_with(route("anthropic", "claude-opus-5-5"), false).await;
    let target = route("openai", "gpt-6.2-sol");
    let spawn = tokio::spawn({
        let host = SessionHost {
            session: session.clone(),
            agent: AgentId::main(),
        };
        let target = target.clone();
        async move { host.spawn_agent(spec(Some(target))).await }
    });
    let perm_id = await_pending_permission(&session).await;
    session
        .meta
        .write()
        .unwrap_or_else(|p| p.into_inner())
        .model = route("google", "gemini-4-neon-high");
    assert!(session.resolve_permission(&perm_id, PermissionDecision::AllowOnce, None));
    match spawn.await.unwrap() {
        Err(ToolError::Denied(msg)) => {
            assert!(msg.contains("session route changed"), "deny reason: {msg}");
        }
        other => panic!("expected Denied on cross-family switch, got {other:?}"),
    }

    // Switching to another gpt model makes the target same-family, so commit passes.
    let (_t2, session2) = session_with(route("anthropic", "claude-opus-5-5"), false).await;
    let spawn2 = tokio::spawn({
        let host = SessionHost {
            session: session2.clone(),
            agent: AgentId::main(),
        };
        let target = target.clone();
        async move { host.spawn_agent(spec(Some(target))).await }
    });
    let perm_id = await_pending_permission(&session2).await;
    session2
        .meta
        .write()
        .unwrap_or_else(|p| p.into_inner())
        .model = route("openai", "gpt-5.5");
    assert!(session2.resolve_permission(&perm_id, PermissionDecision::AllowOnce, None));
    let id = spawn2
        .await
        .unwrap()
        .expect("same-family after switch should commit");
    assert_eq!(subagent_model(&session2, &id), target);
}
