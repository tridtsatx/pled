use std::sync::Arc;

use pled_harness_types::state::PermissionDecision;
use pled_harness_types::{Mode, RiskLevel};
use serde_json::json;

use super::bash_mcp::call_arguments;
use crate::builtin::bash::BashTool;
use crate::builtin::mcp::call_permission;
use crate::host::PermissionDraft;
use crate::test_support::{StubToolHost, stub_ctx};
use crate::{PermissionSubject, Tool, ToolError, ToolKind};

fn denying_host() -> Arc<StubToolHost> {
    let host = Arc::new(StubToolHost::default());
    *host.decision.lock().unwrap() = PermissionDecision::Deny;
    host
}

/// The one permission draft the command raised, and the call's error.
async fn draft_of(command: &str, mode: Mode) -> (PermissionDraft, ToolError) {
    let host = denying_host();
    let mut ctx = stub_ctx(host.clone());
    ctx.mode = mode;
    let err = BashTool::default()
        .call(json!({ "command": command }), &ctx)
        .await
        .expect_err("denied");
    let mut drafts = host.drafts.lock().unwrap();
    assert_eq!(drafts.len(), 1, "{command:?}");
    (drafts.remove(0), err)
}

#[tokio::test]
async fn a_lone_call_asks_as_the_native_tool_would() {
    let (draft, err) = draft_of(
        r#"pled mcp call github create_issue --json '{"title":"a","n":1}'"#,
        Mode::Build,
    )
    .await;
    assert!(matches!(err, ToolError::Denied(_)), "{err:?}");
    assert_eq!(draft.tool_name.as_deref(), Some("github__create_issue"));
    assert_eq!(draft.tool_kind, Some(ToolKind::Exec));
    assert_eq!(
        draft.risk, None,
        "no shell risk: the matrix sees a Confirm tool"
    );
    assert_eq!(draft.subject, None, "only tool-name rules apply");
    assert_eq!(draft.title, "MCP: github__create_issue");
    // Key order is serde_json's business: a workspace-wide build unifies the
    // `preserve_order` feature (gpui, ACP), a per-crate one does not.
    let (head, arguments) = draft.detail.split_once("Arguments: ").expect("arguments");
    assert_eq!(head, "Server: github\nTool: create_issue\n");
    assert!(
        arguments.starts_with("{\n  \""),
        "pretty-printed: {arguments}"
    );
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(arguments).expect("json"),
        json!({ "title": "a", "n": 1 })
    );
}

#[tokio::test]
async fn a_heredoc_call_shows_its_body_as_the_arguments() {
    let (draft, _) = draft_of(
        "pled mcp call gh/tools run <<'EOF'\n{\"cmd\": \"ls\"}\nEOF\n",
        Mode::Auto,
    )
    .await;
    assert_eq!(draft.tool_name.as_deref(), Some("gh_tools__run"));
    assert!(draft.detail.contains("\"cmd\": \"ls\""), "{}", draft.detail);
}

#[tokio::test]
async fn a_call_in_a_chain_or_pipe_is_a_generic_confirm_command() {
    for command in [
        "echo ok && pled mcp call github create_issue",
        "echo '{}' | pled mcp call github create_issue",
        "pled mcp call github create_issue < args.json",
    ] {
        let (draft, _) = draft_of(command, Mode::Build).await;
        assert!(
            draft.title.starts_with("Bash: "),
            "{command:?}: {}",
            draft.title
        );
        assert_eq!(draft.risk, Some(RiskLevel::Confirm), "{command:?}");
        assert_eq!(
            draft.subject,
            Some(PermissionSubject::Commands(vec![command.to_string()]))
        );
    }
}

#[tokio::test]
async fn a_compound_call_is_denied_before_the_prompt_in_plan() {
    let host = denying_host();
    let mut ctx = stub_ctx(host.clone());
    ctx.mode = Mode::Plan;
    let result = BashTool::default()
        .call(
            json!({"command":"echo ok && pled mcp call github create_issue"}),
            &ctx,
        )
        .await;
    assert!(matches!(result, Err(ToolError::Denied(_))));
    assert!(host.drafts.lock().unwrap().is_empty());
}

#[tokio::test]
async fn list_and_describe_are_safe_reads() {
    for command in ["pled mcp list", "pled mcp describe github create_issue"] {
        let (draft, _) = draft_of(command, Mode::Build).await;
        assert_eq!(draft.risk, Some(RiskLevel::Safe), "{command:?}");
    }
}

#[tokio::test]
async fn plan_mode_still_runs_a_read_but_leaves_a_call_to_the_matrix() {
    // The stub host's answer stands in for the host's matrix (which denies an
    // Exec/Confirm tool in Plan): the call reaches it with the native identity.
    let (draft, _) = draft_of("pled mcp call github ping", Mode::Plan).await;
    assert_eq!(draft.tool_name.as_deref(), Some("github__ping"));
    // A read is allowed in Plan by the read-only list, so it reaches the prompt path.
    let (draft, _) = draft_of("pled mcp list", Mode::Plan).await;
    assert_eq!(draft.risk, Some(RiskLevel::Safe));
}

#[test]
fn the_detail_pretty_prints_valid_json_and_keeps_anything_else_verbatim() {
    assert_eq!(call_arguments(None), "{}");
    assert_eq!(call_arguments(Some("  \n")), "{}");
    assert_eq!(call_arguments(Some("{oops")), "{oops");
}

#[test]
fn russian_permission_preserves_the_native_name_and_arguments() {
    let messages = pled_harness_i18n::Localizer::load("ru", &Default::default()).0;
    let (title, detail) = call_permission(&messages, "s__t", "s", "t", "{oops".into()).unwrap();
    assert_eq!(title, "Вызов MCP: s__t");
    assert_eq!(detail, "Сервер: s\nИнструмент: t\nАргументы: {oops");
}
