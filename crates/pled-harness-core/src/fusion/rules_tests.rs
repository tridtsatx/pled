use super::rules::*;

fn run(decider: &RuleDecider, signals: &[Signal]) -> (Standing, Vec<Option<Handover>>) {
    let mut standing = Standing::default();
    let mut verdicts = Vec::new();
    for signal in signals {
        standing.observe(*signal);
        let verdict = decider.decide(&standing, signal);
        if matches!(verdict, Some(Handover::TakeOver { .. })) {
            standing.lead_has_work = true;
        }
        verdicts.push(verdict);
    }
    (standing, verdicts)
}

const FAILED: Signal = Signal::SidekickReported(Outcome::Failed);
const DONE: Signal = Signal::SidekickReported(Outcome::Done);

#[test]
fn n_failures_in_a_row_hand_the_work_to_the_lead_once() {
    let decider = RuleDecider { max_failures: 3 };
    let (standing, verdicts) = run(&decider, &[FAILED, FAILED, FAILED, FAILED]);
    assert_eq!(
        verdicts,
        vec![None, None, Some(Handover::TakeOver { failures: 3 }), None],
        "told once, not on every later failure"
    );
    assert!(standing.lead_has_work);
}

#[test]
fn a_success_resets_the_count() {
    let decider = RuleDecider { max_failures: 2 };
    let (standing, verdicts) = run(&decider, &[FAILED, DONE, FAILED]);
    assert!(verdicts.iter().all(Option::is_none));
    assert_eq!(standing.failures, 1);
    assert!(!standing.lead_has_work);
}

#[test]
fn the_user_speaking_clears_the_pause() {
    let decider = RuleDecider::default();
    let (standing, _) = run(&decider, &[FAILED, FAILED, Signal::UserTurn]);
    assert_eq!(standing, Standing::default());
}

#[test]
fn a_question_and_a_compaction_each_ask_the_lead_to_act() {
    let decider = RuleDecider::default();
    let (_, verdicts) = run(&decider, &[Signal::SidekickAsked, Signal::LeadCompacted]);
    assert_eq!(
        verdicts,
        vec![Some(Handover::Answer), Some(Handover::Replan)]
    );
}

#[test]
fn a_compaction_forgives_earlier_failures() {
    let decider = RuleDecider { max_failures: 2 };
    let (standing, _) = run(&decider, &[FAILED, Signal::LeadCompacted, FAILED]);
    assert_eq!(standing.failures, 1, "the re-plan starts a fresh count");
}

#[test]
fn every_handover_has_a_notice_the_lead_can_act_on() {
    assert!(
        Handover::TakeOver { failures: 2 }
            .notice()
            .contains("2 runs")
    );
    assert!(Handover::Answer.notice().contains("`delegate`"));
    assert!(Handover::Replan.notice().contains("compacted"));
}

/// The seam: a decider other than the rules plugs in without touching the
/// counters or the delivery.
#[test]
fn another_decider_can_stand_in() {
    struct Always;
    impl Decider for Always {
        fn decide(&self, _: &Standing, _: &Signal) -> Option<Handover> {
            Some(Handover::Replan)
        }
    }
    let team = super::Team::default();
    assert_eq!(team.signal(&Always, DONE), Some(Handover::Replan));
}

#[test]
fn a_report_is_bounded_and_classified() {
    use super::brief::{REPORT_CAP_CHARS, bound_report};
    let long = format!("{}\nRESULT: failed\n", "x".repeat(50_000));
    let report = bound_report(&long, false, 100_000);
    assert_eq!(report.outcome, Outcome::Failed);
    assert!(report.text.chars().count() <= REPORT_CAP_CHARS + 200);

    // The generic injection cap still applies when it is the tighter one.
    assert!(bound_report(&long, false, 1_000).text.chars().count() <= 1_200);

    assert_eq!(
        bound_report("did it\nRESULT: done", false, 9_000).outcome,
        Outcome::Done
    );
    assert_eq!(
        bound_report("half\nRESULT: partial", false, 9_000).outcome,
        Outcome::Done
    );
    assert_eq!(
        bound_report("no marker at all", false, 9_000).outcome,
        Outcome::Done
    );
    assert_eq!(
        bound_report("anything", true, 9_000).outcome,
        Outcome::Failed
    );
    // A marker in the middle of the text is prose, not a verdict.
    assert_eq!(
        bound_report("RESULT: failed\nbut then it worked", false, 9_000).outcome,
        Outcome::Done
    );
}
