//! Fusion flows over the fixture in `team_tests`: delegation, questions, failures.

use super::*;

#[tokio::test]
async fn the_lead_delegates_and_reads_the_sidekicks_report() {
    let fx = fx(Cast {
        opus: vec![
            call_step(
                "c1",
                "delegate",
                serde_json::json!({"task": "rename foo to bar"}),
            ),
            text_step("handed over"),
            text_step("reviewed: the rename is complete"),
        ],
        swe: vec![text_step("renamed foo to bar in 3 files\nRESULT: done")],
        ..Cast::default()
    })
    .await;
    fx.session.set_fusion(Some(choice())).await.unwrap();

    let mut events = fx.session.events.subscribe();
    persist_user(&fx, "rename foo to bar everywhere").await;
    turn::start_turn(fx.session.clone(), fx.lead.clone());
    wait_main_turns(&mut events, 2).await;

    // One sidekick, on its own route, with the brief and the task as its first message.
    let cards = sidekicks(&fx);
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].model, sidekick_route());
    let first = &fx.swe.requests()[0];
    assert_eq!(first.model, "swe");
    let opening = first.messages[0].text();
    assert!(opening.contains("sidekick of a Fusion pair"), "{opening}");
    assert!(opening.contains("rename foo to bar"), "{opening}");
    let names: Vec<&str> = first.tools.iter().map(|t| t.name.as_str()).collect();
    assert!(
        names.contains(&"ask_parent"),
        "the way back is there: {names:?}"
    );
    assert!(
        !names.contains(&"delegate") && !names.contains(&"agent"),
        "{names:?}"
    );

    // The lead's second turn was driven by the report and carries it.
    let requests = fx.opus.requests();
    assert_eq!(requests.len(), 3);
    assert!(requests[0].tools.iter().any(|t| t.name == "delegate"));
    let last = requests[2]
        .messages
        .iter()
        .map(|m| m.text())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(last.contains("<agent_finished"), "{last}");
    assert!(last.contains("renamed foo to bar in 3 files"), "{last}");
}

#[tokio::test]
async fn a_second_delegation_continues_the_same_sidekick() {
    let fx = fx(Cast {
        swe: vec![
            text_step("explored the parser\nRESULT: done"),
            text_step("fixed the parser\nRESULT: done"),
        ],
        ..Cast::default()
    })
    .await;
    fx.session.set_fusion(Some(choice())).await.unwrap();

    super::super::delegate(&fx.session, &fx.lead, "explore the parser")
        .await
        .unwrap();
    sidekick_reaches(&fx, AgentStatus::Finished).await;
    let first = sidekicks(&fx)[0].id.clone();

    let said = super::super::delegate(&fx.session, &fx.lead, "now fix it")
        .await
        .unwrap();
    assert!(said.contains("resumed it with its context"), "{said}");
    wait_for_requests(&fx.swe, 2).await;

    assert_eq!(
        sidekicks(&fx).len(),
        1,
        "one persistent sidekick per session"
    );
    assert_eq!(sidekicks(&fx)[0].id, first);
    let second = &fx.swe.requests()[1];
    let history = second
        .messages
        .iter()
        .map(|m| m.text())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        history.contains("explore the parser"),
        "its earlier work is still its context"
    );
    assert!(history.contains("now fix it"), "{history}");
}

#[tokio::test]
async fn delegation_is_refused_outside_fusion_and_for_empty_or_huge_tasks() {
    let fx = fx(Cast::default()).await;
    let off = super::super::delegate(&fx.session, &fx.lead, "x")
        .await
        .unwrap_err();
    assert!(off.to_string().contains("not active"), "{off}");

    fx.session.set_fusion(Some(choice())).await.unwrap();
    assert!(
        super::super::delegate(&fx.session, &fx.lead, "  ")
            .await
            .is_err()
    );
    let huge = "x".repeat(super::super::brief::TASK_CAP_CHARS + 1);
    assert!(
        super::super::delegate(&fx.session, &fx.lead, &huge)
            .await
            .is_err()
    );
    assert!(sidekicks(&fx).is_empty(), "nothing was spawned");
}

#[tokio::test]
async fn the_name_sidekick_is_reserved_for_the_pair() {
    use pled_harness_tools::{AgentSpec, ToolHost};
    let fx = fx(Cast::default()).await;
    fx.session.set_fusion(Some(choice())).await.unwrap();
    let host = crate::host::SessionHost {
        session: fx.session.clone(),
        agent: AgentId::main(),
    };
    let err = host
        .spawn_agent(AgentSpec {
            prompt: "x".into(),
            name: Some("sidekick".into()),
            model: None,
            effort: None,
            fork: false,
            tools: None,
            exclude_tools: None,
        })
        .await
        .unwrap_err();
    assert!(err.to_string().contains("delegate"), "{err}");
}

#[tokio::test]
async fn the_fusion_entry_is_not_offered_as_a_subagent_model() {
    use pled_harness_tools::ToolHost;
    let fx = fx(Cast::default()).await;
    let host = crate::host::SessionHost {
        session: fx.session.clone(),
        agent: AgentId::main(),
    };
    let offered = host.list_models().await;
    assert!(
        offered.iter().any(|model| model.route == lead_route()),
        "real models are listed"
    );
    assert!(
        offered
            .iter()
            .all(|model| !pled_harness_types::is_fusion_route(&model.route)),
        "the pair is not a model a subagent could run on"
    );
}

// ---------------------------------------------------------------- escalation

#[tokio::test]
async fn a_sidekick_question_reaches_the_lead_and_the_answer_goes_back() {
    let fx = fx(Cast {
        swe: vec![
            call_step(
                "q1",
                "ask_parent",
                serde_json::json!({"question": "sqlite or postgres?"}),
            ),
            text_step("used sqlite\nRESULT: done"),
        ],
        ..Cast::default()
    })
    .await;
    fx.session.set_fusion(Some(choice())).await.unwrap();

    super::super::delegate(&fx.session, &fx.lead, "add the store")
        .await
        .unwrap();
    sidekick_reaches(&fx, AgentStatus::WaitingParent).await;

    let seen = lead_sees(&fx, "Fusion: the sidekick is blocked").await;
    assert!(seen.contains("sqlite or postgres?"), "{seen}");

    let said = super::super::delegate(&fx.session, &fx.lead, "sqlite")
        .await
        .unwrap();
    assert!(said.contains("answered it"), "{said}");
    sidekick_reaches(&fx, AgentStatus::Finished).await;
    assert_eq!(
        sidekicks(&fx).len(),
        1,
        "the answer continued the same sidekick"
    );
    let continued = &fx.swe.requests()[1];
    assert!(
        tool_results(continued).iter().any(|r| r.contains("sqlite")),
        "the answer is the ask_parent call's result: {:?}",
        tool_results(continued)
    );
}

// ---------------------------------------------------------------- switching rules

#[tokio::test]
async fn repeated_sidekick_failures_hand_the_work_to_the_lead_until_the_user_speaks() {
    let fx = fx(Cast {
        swe_fails: true,
        ..Cast::default()
    })
    .await;
    fx.session.set_fusion(Some(choice())).await.unwrap();

    for attempt in 1..=SIDEKICK_MAX_FAILURES {
        super::super::delegate(&fx.session, &fx.lead, &format!("try {attempt}"))
            .await
            .unwrap();
        sidekick_failed_runs(&fx, attempt as usize).await;
    }
    lead_sees(&fx, "failed 2 runs in a row").await;

    let refused = super::super::delegate(&fx.session, &fx.lead, "try again")
        .await
        .unwrap_err();
    assert!(refused.to_string().contains("paused"), "{refused}");

    // The user's message lifts the pause and clears the count.
    super::super::note(&fx.session, Signal::UserTurn);
    assert!(fx.session.fusion_team.delegation_open());
    assert_eq!(fx.session.fusion_team.standing().failures, 0);
}

#[tokio::test]
async fn a_failed_sidekick_is_replaced_not_resumed() {
    let fx = fx(Cast {
        swe_fails: true,
        ..Cast::default()
    })
    .await;
    fx.session.set_fusion(Some(choice())).await.unwrap();
    super::super::delegate(&fx.session, &fx.lead, "one")
        .await
        .unwrap();
    sidekick_failed_runs(&fx, 1).await;
    super::super::delegate(&fx.session, &fx.lead, "two")
        .await
        .unwrap();
    sidekick_failed_runs(&fx, 2).await;
    assert_eq!(
        sidekicks(&fx).len(),
        2,
        "a failed subagent cannot be resumed"
    );
}

#[tokio::test]
async fn compaction_tells_the_lead_to_replan() {
    let fx = fx(Cast::default()).await;
    fx.session.set_fusion(Some(choice())).await.unwrap();
    // `note` is the one call the compaction path makes.
    super::super::note(&fx.session, Signal::LeadCompacted);
    let seen = lead_has_seen(&fx.lead);
    assert!(seen.contains("context was just compacted"), "{seen}");
    assert!(
        seen.contains("agent list"),
        "it points at how to check the sidekick"
    );
}

#[tokio::test]
async fn rules_do_nothing_outside_fusion() {
    let fx = fx(Cast::default()).await;
    super::super::note(&fx.session, Signal::SidekickAsked);
    super::super::note(&fx.session, Signal::SidekickReported(Outcome::Failed));
    assert!(fx.lead.injections.peek_all().is_empty());
    assert_eq!(fx.session.fusion_team.standing().failures, 0);
}

// ---------------------------------------------------------------- bounded context

#[tokio::test]
async fn the_sidekicks_report_is_capped_before_the_lead_reads_it() {
    let long = format!("{}\nRESULT: done", "w".repeat(40_000));
    let fx = fx(Cast {
        swe: vec![text_step(&long)],
        ..Cast::default()
    })
    .await;
    fx.session.set_fusion(Some(choice())).await.unwrap();
    super::super::delegate(&fx.session, &fx.lead, "summarise everything")
        .await
        .unwrap();
    sidekick_reaches(&fx, AgentStatus::Finished).await;

    let seen = lead_sees(&fx, "<agent_finished").await;
    let start = seen.find("<agent_finished").unwrap();
    let end = seen
        .find("</agent_finished>")
        .expect("the report is closed");
    let reported = &seen[start..end];
    assert!(
        reported.chars().count() <= super::super::brief::REPORT_CAP_CHARS + 300,
        "{} chars of a 40 000-char report",
        reported.chars().count()
    );
    assert!(
        reported.contains("RESULT: done"),
        "the verdict at the tail survives the cut"
    );
    // The card the UI shows is bounded the same way.
    assert!(
        sidekicks(&fx)[0]
            .summary
            .as_deref()
            .unwrap()
            .chars()
            .count()
            < 7_000
    );
}

// ---------------------------------------------------------------- helpers
