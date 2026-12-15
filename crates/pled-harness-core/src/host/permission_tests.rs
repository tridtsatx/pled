//! The permission flow with `[permissions]` rules and project grants: deny
//! wins in every mode, allow rules skip the prompt only up to `Low`, and the
//! `AllowProject` answer persists the rule the request offered.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use pled_harness_tools::host::{PermissionDraft, PermissionOutcome};
use pled_harness_tools::{PermissionSubject, ToolHost, ToolKind};
use pled_harness_types::{
    AgentId, CallId, Mode, PermissionDecision, PermissionRequest, PermissionsConfig, RiskLevel,
    ZdrMode,
};

use super::zdr::new_session_with;
use crate::host::SessionHost;
use crate::permissions::PermissionState;
use crate::session::Session;

fn config(allow: &[&str], deny: &[&str]) -> PermissionsConfig {
    PermissionsConfig {
        allow: allow.iter().map(|s| s.to_string()).collect(),
        deny: deny.iter().map(|s| s.to_string()).collect(),
        ..PermissionsConfig::default()
    }
}

/// The session's temp cwd, the grants dir, the session, the grants file.
type Fixture = (tempfile::TempDir, tempfile::TempDir, Arc<Session>, PathBuf);

/// A session whose rules come from `config`, with project grants in a temp
/// config dir of their own (outside the project, as in production).
fn session(config: PermissionsConfig) -> Fixture {
    let grants_dir = tempfile::tempdir().unwrap();
    let file = grants_dir
        .path()
        .join(crate::permissions::grants::FILE_NAME);
    let grants_file = file.clone();
    let (temp, session) = new_session_with(ZdrMode::Off, move |cwd| {
        PermissionState::new(&config, cwd, Some(grants_file))
    });
    (temp, grants_dir, session, file)
}

fn set_mode(session: &Session, mode: Mode) {
    session.meta.write().unwrap().mode = mode;
}

fn bash(command: &str, risk: RiskLevel) -> PermissionDraft {
    PermissionDraft::new(
        AgentId::main(),
        "main",
        CallId::generate(),
        format!("Bash: {command}"),
        command,
        Some(risk),
    )
    .with_tool("bash", ToolKind::Exec)
    .with_subject(PermissionSubject::Commands(vec![command.to_string()]))
}

fn write(path: &Path) -> PermissionDraft {
    PermissionDraft::new(
        AgentId::main(),
        "main",
        CallId::generate(),
        format!("Write {}", path.display()),
        "diff",
        None,
    )
    .with_tool("write", ToolKind::Edit)
    .with_subject(PermissionSubject::Paths(vec![path.to_path_buf()]))
}

fn host(session: &Arc<Session>) -> SessionHost {
    SessionHost {
        session: session.clone(),
        agent: AgentId::main(),
    }
}

/// Run `draft`; if it prompts, return the prompt and answer it with `answer`.
async fn ask(
    session: &Arc<Session>,
    draft: PermissionDraft,
    answer: PermissionDecision,
) -> (PermissionOutcome, Option<PermissionRequest>) {
    let task = {
        let host = host(session);
        tokio::spawn(async move { host.request_permission(draft).await })
    };
    let mut prompt = None;
    for _ in 0..200 {
        if task.is_finished() {
            break;
        }
        if let Some(request) = session.permissions.pending().into_iter().next() {
            assert!(session.resolve_permission(&request.id, answer, None));
            prompt = Some(request);
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    (task.await.unwrap(), prompt)
}

#[tokio::test]
async fn a_deny_rule_denies_in_every_mode() {
    let (_temp, _grants, session, _) = session(config(&["bash"], &["bash:git push *"]));
    for mode in [Mode::Build, Mode::Auto, Mode::Bypass] {
        set_mode(&session, mode);
        let (outcome, prompt) = ask(
            &session,
            bash("ls && git push", RiskLevel::Safe),
            PermissionDecision::AllowOnce,
        )
        .await;
        assert!(prompt.is_none(), "{mode:?}");
        assert_eq!(outcome.decision, PermissionDecision::Deny, "{mode:?}");
        assert!(
            outcome.reason.unwrap().contains("bash:git push *"),
            "{mode:?}"
        );
    }
}

#[tokio::test]
async fn an_unsure_deny_asks_even_where_the_gate_allows() {
    let (_temp, _grants, session, _) = session(config(&["bash"], &["bash:git push *"]));
    set_mode(&session, Mode::Bypass);
    let (outcome, prompt) = ask(
        &session,
        // `p` may be a user alias for `push`.
        bash("git p origin", RiskLevel::Safe),
        PermissionDecision::Deny,
    )
    .await;
    let prompt = prompt.expect("a possible deny match is asked about");
    assert_eq!(prompt.project_rule, None, "no grant offered against a deny");
    assert_eq!(outcome.decision, PermissionDecision::Deny);

    // Unrelated commands keep the mode's answer.
    let (outcome, prompt) = ask(
        &session,
        bash("git status", RiskLevel::Safe),
        PermissionDecision::Deny,
    )
    .await;
    assert!(prompt.is_none());
    assert_eq!(outcome.decision, PermissionDecision::AllowOnce);
}

#[tokio::test]
async fn an_allow_rule_skips_the_prompt_only_up_to_low() {
    let (temp, _grants, session, _) = session(config(&["bash:rm -rf target", "edit:src/**"], &[]));
    let (outcome, prompt) = ask(
        &session,
        bash("rm -rf target", RiskLevel::Low),
        PermissionDecision::Deny,
    )
    .await;
    assert!(prompt.is_none());
    assert_eq!(outcome.decision, PermissionDecision::AllowOnce);

    let (outcome, prompt) = ask(
        &session,
        bash("rm -rf target", RiskLevel::Confirm),
        PermissionDecision::Deny,
    )
    .await;
    assert!(prompt.is_some(), "Confirm still asks");
    assert_eq!(outcome.decision, PermissionDecision::Deny);

    let (outcome, prompt) = ask(
        &session,
        write(&temp.path().join("src/main.rs")),
        PermissionDecision::Deny,
    )
    .await;
    assert!(prompt.is_none());
    assert_eq!(outcome.decision, PermissionDecision::AllowOnce);

    let (_, prompt) = ask(
        &session,
        write(&temp.path().join("Cargo.toml")),
        PermissionDecision::Deny,
    )
    .await;
    assert!(prompt.is_some(), "outside the glob asks");

    // Plan mode's denial is out of an allow rule's reach.
    set_mode(&session, Mode::Plan);
    let (outcome, prompt) = ask(
        &session,
        bash("rm -rf target", RiskLevel::Low),
        PermissionDecision::AllowOnce,
    )
    .await;
    assert!(prompt.is_none());
    assert_eq!(outcome.decision, PermissionDecision::Deny);
}

#[tokio::test]
async fn allow_project_persists_the_offered_rule() {
    let (_temp, _grants, session, file) = session(PermissionsConfig::default());
    let (outcome, prompt) = ask(
        &session,
        bash("cargo clean", RiskLevel::Low),
        PermissionDecision::AllowProject,
    )
    .await;
    let prompt = prompt.expect("no rule yet: the user is asked");
    assert_eq!(prompt.project_rule.as_deref(), Some("bash:cargo clean *"));
    assert_eq!(outcome.decision, PermissionDecision::AllowProject);
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .contains("bash:cargo clean *")
    );

    // The grant covers the prefix from now on, and only the prefix.
    let (outcome, prompt) = ask(
        &session,
        bash("cargo clean -p foo", RiskLevel::Low),
        PermissionDecision::Deny,
    )
    .await;
    assert!(prompt.is_none());
    assert_eq!(outcome.decision, PermissionDecision::AllowOnce);
    let (_, prompt) = ask(
        &session,
        bash("cargo clean; rm -rf target", RiskLevel::Low),
        PermissionDecision::Deny,
    )
    .await;
    assert!(prompt.is_some(), "a chain is not covered by the grant");
}

#[tokio::test]
async fn allow_project_without_an_offered_rule_allows_once() {
    let (temp, _grants, session, file) = session(PermissionsConfig::default());
    let path = temp.path().join("src/main.rs");
    let (outcome, prompt) = ask(&session, write(&path), PermissionDecision::AllowProject).await;
    assert_eq!(prompt.expect("an edit asks in Build").project_rule, None);
    assert_eq!(outcome.decision, PermissionDecision::AllowOnce);
    assert!(!file.exists(), "nothing persisted");
    let (_, prompt) = ask(&session, write(&path), PermissionDecision::Deny).await;
    assert!(prompt.is_some(), "and nothing granted");
}

/// An invalid rule, or one naming a tool the session lacks, is reported in
/// the transcript: a deny rule that does nothing must not look in force.
#[tokio::test]
async fn rules_not_in_force_are_reported_to_the_user() {
    let (_temp, _grants, session, _) = session(config(
        &["github__get_pr"],
        &["bash:$X", "webfech", "server__tool"],
    ));
    super::zdr::add_main_agent(&session);
    crate::permissions::notify_rule_problems(&session);
    let main = session.main_agent().unwrap();
    let notices: Vec<String> = main
        .transcript_tail(None, 50)
        .0
        .into_iter()
        .filter_map(|item| {
            if let pled_harness_types::TranscriptKind::Notice { text, .. } = item.kind {
                Some(text)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(notices.len(), 1, "{notices:?}");
    // Opening the session again with the same rules does not repeat it.
    crate::permissions::notify_rule_problems(&session);
    assert_eq!(main.transcript_tail(None, 50).0.len(), 1);
    let notice = &notices[0];
    assert!(notice.contains("bash:$X"), "{notice}");
    assert!(notice.contains("webfech"), "{notice}");
    assert!(
        !notice.contains("server__tool"),
        "MCP names load later: {notice}"
    );
    assert!(!notice.contains("github__get_pr"), "{notice}");

    // Nothing to report: no notice.
    let (_temp2, _grants2, quiet, _) = self::session(PermissionsConfig::default());
    super::zdr::add_main_agent(&quiet);
    crate::permissions::notify_rule_problems(&quiet);
    assert!(
        quiet
            .main_agent()
            .unwrap()
            .transcript_tail(None, 50)
            .0
            .is_empty()
    );
}

/// What the `read` tool asks for a secret file; `attached` when the user attached that
/// exact file to the conversation.
fn secret_read(path: &str, attached: bool) -> PermissionDraft {
    let draft = PermissionDraft::new(
        AgentId::main(),
        "main",
        CallId::generate(),
        format!("Read secret file: {path}"),
        format!("{path} is a credential or secret file"),
        Some(RiskLevel::Confirm),
    )
    .with_tool("read", ToolKind::Exec);
    if attached {
        draft.with_user_attached()
    } else {
        draft
    }
}

#[tokio::test]
async fn an_attachment_turns_the_secret_prompt_into_an_allow() {
    let (_temp, _grants, session, _) = session(PermissionsConfig::default());
    for mode in [Mode::Build, Mode::Auto] {
        set_mode(&session, mode);
        let (outcome, prompt) = ask(
            &session,
            secret_read("/srv/inbox/.env", true),
            PermissionDecision::Deny,
        )
        .await;
        assert!(prompt.is_none(), "{mode:?}: the attachment was the consent");
        assert_eq!(outcome.decision, PermissionDecision::AllowOnce, "{mode:?}");

        // The same read of a file nobody attached asks.
        let (outcome, prompt) = ask(
            &session,
            secret_read("/srv/inbox/.env", false),
            PermissionDecision::Deny,
        )
        .await;
        assert!(prompt.is_some(), "{mode:?}");
        assert_eq!(outcome.decision, PermissionDecision::Deny, "{mode:?}");
    }
}

#[tokio::test]
async fn a_deny_rule_still_wins_over_an_attachment() {
    let (_temp, _grants, session, _) = session(config(&[], &["read"]));
    for mode in [Mode::Build, Mode::Auto, Mode::Bypass] {
        set_mode(&session, mode);
        let (outcome, prompt) = ask(
            &session,
            secret_read("/srv/inbox/.env", true),
            PermissionDecision::AllowOnce,
        )
        .await;
        assert!(prompt.is_none(), "{mode:?}");
        assert_eq!(outcome.decision, PermissionDecision::Deny, "{mode:?}");
        assert!(outcome.reason.unwrap().contains("read"), "{mode:?}");
    }
}

#[tokio::test]
async fn plan_mode_still_refuses_an_attached_secret() {
    let (_temp, _grants, session, _) = session(PermissionsConfig::default());
    set_mode(&session, Mode::Plan);
    let (outcome, prompt) = ask(
        &session,
        secret_read("/srv/inbox/.env", true),
        PermissionDecision::AllowOnce,
    )
    .await;
    assert!(prompt.is_none());
    assert_eq!(outcome.decision, PermissionDecision::Deny);
    assert!(outcome.reason.unwrap().contains("plan mode"));
}
