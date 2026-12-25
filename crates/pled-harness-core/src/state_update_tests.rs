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
    let mut announced = Announced::baseline(0, 0);
    announced.environment = true;
    announced.date = "2026-12-08".to_string();
    announced
}

fn compose(announced: &Announced, mode: Mode, plan: &Plan, date: &str) -> Option<String> {
    super::compose(announced, ENV, Some((mode, plan, false)), date, None, false)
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
    let fresh = Announced::baseline(0, 0);
    let p = plan(1, vec![item("p1", "x", PlanStatus::Active)]);
    let main = super::compose(
        &fresh,
        ENV,
        Some((Mode::Plan, &p, false)),
        "2026-12-08",
        None,
        false,
    )
    .unwrap();
    assert!(
        main.starts_with(&format!("<state_update>\n{ENV}\n")),
        "{main}"
    );
    assert!(main.contains("Mode: plan."), "{main}");
    assert!(main.contains("[*] p1: x"), "{main}");
    assert_eq!(main.matches("Date:").count(), 1, "{main}");

    let sub = super::compose(&fresh, ENV, None, "2026-12-08", None, false).unwrap();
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
    let lines: Vec<&str> = Mode::CYCLE
        .iter()
        .map(|mode| mode_line(*mode, false))
        .collect();
    for (mode, line) in Mode::CYCLE.iter().zip(&lines) {
        assert!(
            line.starts_with(&format!("Mode: {}.", mode.as_str())),
            "{line}"
        );
    }
}

#[test]
fn plan_mode_line_omits_absent_tools_under_freehand() {
    let standard = mode_line(Mode::Plan, false);
    assert!(standard.contains("read-only tools"), "{standard}");
    assert!(standard.contains("network tools"), "{standard}");
    assert!(standard.contains("`plan`"), "{standard}");

    let freehand = mode_line(Mode::Plan, true);
    assert_eq!(
        freehand,
        "Mode: plan. Only read-only `bash` commands run; nothing is edited."
    );
    assert!(!freehand.contains("network tools"), "{freehand}");
    assert!(!freehand.contains("`plan`"), "{freehand}");
    assert!(!freehand.contains("read-only tools"), "{freehand}");

    let composed = super::compose(
        &baseline(),
        ENV,
        Some((Mode::Plan, &Plan::default(), false)),
        "2026-12-08",
        None,
        true,
    )
    .unwrap();
    assert!(composed.contains(freehand), "{composed}");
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

#[test]
fn beginner_mode_notifies_main_agent_on_transitions_only() {
    let base = baseline();
    let empty = Plan::default();
    assert_eq!(
        super::compose(
            &base,
            ENV,
            Some((Mode::Build, &empty, false)),
            "2026-12-08",
            None,
            false,
        ),
        None
    );

    let on = super::compose(
        &base,
        ENV,
        Some((Mode::Build, &empty, true)),
        "2026-12-08",
        None,
        false,
    )
    .unwrap();
    assert!(on.contains("User mode: beginner."), "{on}");
    assert!(on.contains("plain everyday language"), "{on}");
    assert!(on.contains("everyday (non-coding)"), "{on}");

    let sub = super::compose(&base, ENV, None, "2026-12-08", None, false);
    assert_eq!(sub, None, "subagents do not receive beginner mode");

    let mut active = baseline();
    active.beginner_mode = true;
    assert_eq!(
        super::compose(
            &active,
            ENV,
            Some((Mode::Build, &empty, true)),
            "2026-12-08",
            None,
            false,
        ),
        None
    );
    let off = super::compose(
        &active,
        ENV,
        Some((Mode::Build, &empty, false)),
        "2026-12-08",
        None,
        false,
    )
    .unwrap();
    assert!(
        off.contains("User mode: standard (beginner mode off)."),
        "{off}"
    );
}
