use std::sync::Arc;
use std::time::Duration;

use pled_harness_provider::mock::MockResponse;
use pled_harness_types::{Event, Message, Mode, Plan, PlanItem, PlanStatus, Role};

use super::*;
use crate::session::session_tests::setup_test_session_with;

fn item(id: &str, content: &str, status: PlanStatus) -> PlanItem {
    PlanItem {
        id: id.into(),
        content: content.into(),
        status,
        progress: None,
    }
}

fn plan(version: u64, items: Vec<PlanItem>) -> Plan {
    Plan { version, items }
}

const ENV: &str = "Working directory: /w\nDate: 2026-12-08.";

/// A history that already carries the environment of 2026-12-08.
fn baseline() -> Announced {
    let mut announced = Announced::baseline(0, 0, crate::turn::system::EMPTY_MCP_INDEX);
    announced.environment = true;
    announced.date = "2026-12-08".to_string();
    announced
}

fn compose(announced: &Announced, mode: Mode, plan: &Plan, date: &str) -> Option<String> {
    super::compose(announced, ENV, Some((mode, plan)), date, None)
}

#[test]
fn a_cli_index_change_replaces_the_old_index_and_is_bounded() {
    let long = "x".repeat(10_000);
    let servers: Vec<pled_harness_mcp::cli_index::CliServer> = (0..40)
        .map(|i| pled_harness_mcp::cli_index::CliServer {
            name: format!("server{i}"),
            description: long.clone(),
            tools: Some(3),
        })
        .collect();
    let index = pled_harness_mcp::cli_index::render_index(&servers).unwrap();
    let text = super::compose(&baseline(), ENV, None, "2026-12-08", Some(&index)).unwrap();
    assert!(text.contains("<mcp_cli_index>"), "{text}");
    assert!(text.contains("replaces"), "{text}");
    assert!(text.contains("server0 (3 tools)"), "{text}");
    assert!(text.contains("more; `pled mcp list`"), "{text}");
    assert!(text.chars().count() < 3_000);
    let mut announced = baseline();
    announced.mcp_index = index.clone();
    assert!(
        super::compose(&announced, ENV, None, "2026-12-08", Some(&index)).is_none(),
        "the same visible index must not be announced twice"
    );
}

#[test]
fn disabling_the_last_cli_server_explicitly_clears_the_old_index() {
    let mut announced = baseline();
    announced.mcp_index = "- old (1 tool)\n".into();
    let text = super::compose(
        &announced,
        ENV,
        None,
        "2026-12-08",
        Some(crate::turn::system::EMPTY_MCP_INDEX),
    )
    .unwrap();
    assert!(text.contains("No MCP servers"), "{text}");
    assert!(!text.contains("- old"), "{text}");
}

#[test]
fn nothing_changed_nothing_to_say() {
    assert_eq!(
        compose(&baseline(), Mode::Build, &Plan::default(), "2026-12-08"),
        None
    );
}

/// A history starts with the environment, for the main agent and a subagent alike;
/// only the main agent hears about the mode and the plan.
#[test]
fn a_new_history_starts_with_the_environment() {
    let fresh = Announced::baseline(0, 0, crate::turn::system::EMPTY_MCP_INDEX);
    let p = plan(1, vec![item("p1", "x", PlanStatus::Active)]);
    let main = super::compose(&fresh, ENV, Some((Mode::Plan, &p)), "2026-12-08", None).unwrap();
    assert!(
        main.starts_with(&format!("<state_update>\n{ENV}\n")),
        "{main}"
    );
    assert!(main.contains("Mode: plan."), "{main}");
    assert!(main.contains("[*] p1: x"), "{main}");
    assert_eq!(main.matches("Date:").count(), 1, "{main}");

    let sub = super::compose(&fresh, ENV, None, "2026-12-08", None).unwrap();
    assert_eq!(sub, format!("<state_update>\n{ENV}\n</state_update>"));
}

#[test]
fn the_environment_block_is_bounded() {
    let long = "d".repeat(10_000);
    let env = crate::prompt::environment(std::path::Path::new(&long), Some(&long), "2026-12-08");
    assert!(env.len() < 1_000, "{} bytes", env.len());
    assert!(env.starts_with("Working directory: "), "{env}");
    assert!(env.ends_with("Date: 2026-12-08."), "{env}");
}

#[test]
fn a_mode_change_names_the_mode_and_what_it_allows() {
    let text = compose(&baseline(), Mode::Plan, &Plan::default(), "2026-12-08").unwrap();
    assert!(text.starts_with("<state_update>\n") && text.ends_with("\n</state_update>"));
    assert!(text.contains("Mode: plan."), "{text}");
    assert!(text.contains("nothing is edited"), "{text}");
    assert!(!text.contains("Plan ("), "only what changed: {text}");
}

#[test]
fn every_mode_has_its_own_line() {
    let lines: Vec<&str> = Mode::CYCLE.iter().map(|mode| mode_line(*mode)).collect();
    for (mode, line) in Mode::CYCLE.iter().zip(&lines) {
        assert!(
            line.starts_with(&format!("Mode: {}.", mode.as_str())),
            "{line}"
        );
    }
}

#[test]
fn a_new_plan_version_lists_the_plan() {
    let p = plan(
        3,
        vec![
            item("p1", "port the module", PlanStatus::Done),
            item("p2", "write the tests", PlanStatus::Active),
        ],
    );
    let text = compose(&baseline(), Mode::Build, &p, "2026-12-08").unwrap();
    assert!(text.contains("Plan (1 of 2 done):"), "{text}");
    assert!(text.contains("[x] p1: port the module"), "{text}");
    assert!(text.contains("[*] p2: write the tests"), "{text}");
    assert!(!text.contains("Mode:"), "{text}");
}

#[test]
fn an_emptied_plan_is_said_to_be_cleared() {
    let mut announced = baseline();
    announced.plan_version = 4;
    let text = compose(&announced, Mode::Build, &plan(5, Vec::new()), "2026-12-08").unwrap();
    assert!(text.contains("Plan: cleared."), "{text}");
}

#[test]
fn a_new_day_says_the_date() {
    let text = compose(&baseline(), Mode::Build, &Plan::default(), "2026-12-09").unwrap();
    assert!(text.contains("Date: 2026-12-09."), "{text}");
}

#[test]
fn a_long_plan_makes_a_bounded_update() {
    let items = (0..40)
        .map(|i| item(&format!("p{i}"), &"w".repeat(500), PlanStatus::Pending))
        .collect();
    let text = compose(&baseline(), Mode::Build, &plan(1, items), "2026-12-08").unwrap();
    assert_eq!(text.matches("\n[ ] ").count(), MAX_PLAN_LINES);
    assert!(text.contains("20 more items"), "{text}");
    assert!(!text.contains(&"w".repeat(PLAN_ITEM_CHARS + 1)));
    assert!(text.len() < 6_000, "{} bytes", text.len());
}

async fn turn(
    session: &Arc<Session>,
    rx: &mut tokio::sync::broadcast::Receiver<(u64, Event)>,
    text: &str,
) {
    session.submit_user_message(text.into()).await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Ok((_, Event::TurnEnded { agent, .. })) = rx.recv().await
                && agent.is_main()
            {
                return;
            }
        }
    })
    .await
    .expect("the turn ends");
}

fn update_count(messages: &[Arc<Message>]) -> usize {
    messages
        .iter()
        .filter(|m| m.role == Role::User && m.text().contains("<state_update>"))
        .count()
}

/// The point of the whole change: a plan or mode switch between turns must not
/// touch a byte of what the provider already caches.
#[tokio::test(flavor = "multi_thread")]
async fn plan_and_mode_changes_leave_the_cached_prefix_alone() {
    let (core, mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let mut rx = core.subscribe(&id).unwrap();

    mock.push(MockResponse::Text("one".into()));
    turn(&session, &mut rx, "hi").await;

    session.set_mode(Mode::Plan);
    session.set_plan(plan(1, vec![item("p1", "ship it", PlanStatus::Active)]));
    mock.push(MockResponse::Text("two".into()));
    turn(&session, &mut rx, "next").await;

    mock.push(MockResponse::Text("three".into()));
    turn(&session, &mut rx, "again").await;

    let reqs = mock.requests();
    assert_eq!(reqs.len(), 3);
    // S and D are byte-identical: nothing in them depends on the mode or the plan,
    // nor on the working directory or the date.
    assert_eq!(reqs[1].system_static, reqs[0].system_static);
    assert_eq!(reqs[1].system_dynamic, reqs[0].system_dynamic);
    assert_eq!(reqs[2].system_dynamic, reqs[0].system_dynamic);
    assert!(!reqs[0].system_dynamic.contains("Working directory"));
    assert!(!reqs[0].system_dynamic.contains("Date:"));
    // Each request is a byte prefix of the next.
    for (earlier, later) in [(&reqs[0], &reqs[1]), (&reqs[1], &reqs[2])] {
        assert!(later.messages.len() > earlier.messages.len());
        for (a, b) in earlier.messages.iter().zip(&later.messages) {
            assert_eq!(a, b, "the history was rewritten");
        }
    }
    // The environment opens the history, after the first user message.
    assert_eq!(update_count(&reqs[0].messages), 1);
    let first = reqs[0].messages.last().unwrap().text();
    assert!(first.contains("Working directory: "), "{first}");
    assert!(!first.contains("Mode:"), "{first}");
    // The change reached the model once, at the end of the history it was made in.
    let update = reqs[1].messages.last().unwrap();
    assert_eq!(update.role, Role::User);
    let text = update.text();
    assert!(text.contains("Mode: plan."), "{text}");
    assert!(text.contains("[*] p1: ship it"), "{text}");
    assert!(!text.contains("Working directory"), "said once: {text}");
    assert_eq!(update_count(&reqs[1].messages), 2);
    assert_eq!(
        update_count(&reqs[2].messages),
        2,
        "no new update, no repeat"
    );
}

/// The model's own `plan` call already showed it the plan.
#[tokio::test(flavor = "multi_thread")]
async fn a_plan_the_model_saw_in_its_own_result_is_not_announced() {
    let (core, mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    let mut rx = core.subscribe(&id).unwrap();

    mock.push(MockResponse::Text("one".into()));
    turn(&session, &mut rx, "hi").await;
    session.set_plan(plan(2, vec![item("p1", "x", PlanStatus::Pending)]));
    agent.note_plan_seen(2);
    mock.push(MockResponse::Text("two".into()));
    turn(&session, &mut rx, "next").await;

    // Only the environment the first turn opened with.
    assert_eq!(update_count(&mock.requests()[1].messages), 1);
}

#[tokio::test]
async fn a_failed_cli_index_update_is_retried_without_advancing_the_baseline() {
    let (core, mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    let mut rx = core.subscribe(&id).unwrap();
    mock.push(MockResponse::Text("one".into()));
    turn(&session, &mut rx, "hi").await;
    let frozen = agent.frozen_prompt.lock().unwrap().clone().unwrap();

    // A resumed/forked history can carry an index from a pool that no longer exists.
    let old = crate::turn::system::mcp_index_update("- old (1 tool)");
    crate::turn::persist_history_message(
        &session,
        &agent,
        Message::user(format!("<state_update>\n{old}\n</state_update>"))
            .with_kind(pled_harness_types::MessageKind::SystemReminder)
            .hidden(),
    )
    .await
    .unwrap();
    *agent.announced.lock().unwrap() = None;

    session.store.set_fault_injection(true);
    super::sync(&session, &agent, &frozen, true).await;
    session.store.set_fault_injection(false);
    assert_eq!(
        agent.announced.lock().unwrap().as_ref().unwrap().mcp_index,
        "- old (1 tool)",
        "a failed store write must not acknowledge the new index"
    );
    super::sync(&session, &agent, &frozen, true).await;
    super::sync(&session, &agent, &frozen, true).await;
    let history = agent.history.lock().unwrap();
    let updates: Vec<_> = history
        .messages
        .iter()
        .map(|message| message.text())
        .filter(|text| text.contains("<mcp_cli_index>"))
        .collect();
    assert_eq!(
        updates.len(),
        2,
        "one old index and one successful correction"
    );
    assert!(updates[1].contains("No MCP servers"), "{updates:?}");
}

/// After compaction the announcements are folded away: the mode is said again,
/// the plan rides in the summary's pinned section.
#[tokio::test(flavor = "multi_thread")]
async fn a_compaction_makes_the_mode_be_announced_again() {
    let (core, mock, _tmp, id) = setup_test_session_with(|_| {}).await;
    let session = core.session(&id).unwrap();
    let agent = session.main_agent().unwrap();
    let mut rx = core.subscribe(&id).unwrap();
    session.set_mode(Mode::Plan);

    mock.push(MockResponse::Text("one".into()));
    turn(&session, &mut rx, "hi").await;
    assert_eq!(update_count(&mock.requests()[0].messages), 1);

    // As `/compact` and `/clear` do: the history is rewritten.
    agent.note_compacted();
    mock.push(MockResponse::Text("two".into()));
    turn(&session, &mut rx, "next").await;

    let second = &mock.requests()[1];
    assert!(
        second
            .messages
            .iter()
            .filter(|m| m.text().contains("Mode: plan."))
            .count()
            >= 1,
        "the mode must be said again once the old update is gone"
    );
    // The history kept its environment update (this compaction rewrote nothing): it is
    // not said again.
    let environments = second
        .messages
        .iter()
        .filter(|m| m.text().contains("Working directory: "))
        .count();
    assert_eq!(environments, 1);
}
