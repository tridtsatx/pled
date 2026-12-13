use super::*;

fn trial(fill: f32, tokens: u64, passed: Option<bool>) -> Trial {
    Trial {
        fill,
        seed: 0,
        kind: "needle".into(),
        input_tokens: tokens,
        passed,
        error: None,
    }
}

/// `n` trials per fill; `passes[i]` of them pass at fill `i`.
fn run(fills: &[(f32, u64)], passes: &[u32], n: u32) -> QualityRun {
    let mut trials = Vec::new();
    for ((fill, tokens), ok) in fills.iter().zip(passes) {
        for i in 0..n {
            trials.push(trial(*fill, *tokens, Some(i < *ok)));
        }
    }
    QualityRun {
        run_seed: 5,
        window_tokens: 1_000_000,
        pass_bar: 0.8,
        trials,
    }
}

const FILLS: [(f32, u64); 4] = [
    (0.25, 250_000),
    (0.5, 500_000),
    (0.75, 750_000),
    (0.9, 900_000),
];

#[test]
fn the_threshold_is_the_last_fill_before_accuracy_falls_below_the_bar() {
    let t = run(&FILLS, &[6, 6, 4, 2], 6).threshold().unwrap();
    assert_eq!(t.tokens, Some(500_000));
    assert!(t.finding.contains("75%"), "{}", t.finding);
}

#[test]
fn a_run_that_never_drops_states_no_threshold() {
    let t = run(&FILLS, &[6, 6, 6, 5], 6).threshold().unwrap();
    assert_eq!(t.tokens, None);
    assert!(t.finding.contains("no drop up to 900000"), "{}", t.finding);
}

#[test]
fn a_failing_lowest_fill_places_nothing() {
    let t = run(&FILLS, &[2, 1, 0, 0], 6).threshold().unwrap();
    assert_eq!(t.tokens, None);
    assert!(t.finding.contains("not placed"), "{}", t.finding);
}

#[test]
fn failed_requests_do_not_count_against_a_fill() {
    let mut r = run(&FILLS[..2], &[6, 6], 6);
    r.trials.push(trial(0.5, 500_000, None));
    let curve = r.curve();
    assert_eq!(curve[1].counted, 6);
    assert_eq!(r.threshold().unwrap().tokens, None);
}

#[test]
fn missing_usage_or_failed_requests_are_not_a_quality_transition() {
    let mut r = run(&FILLS, &[6, 6, 0, 0], 6);
    for t in &mut r.trials[12..18] {
        t.passed = None;
    }
    let threshold = r.threshold().unwrap();
    assert_eq!(threshold.tokens, None);
    assert!(threshold.finding.contains("incomplete"));
    let mut r = run(&FILLS, &[6, 6, 0, 0], 6);
    r.trials[12].input_tokens = 0;
    assert_eq!(r.threshold().unwrap().tokens, None);
}

#[test]
fn an_empty_run_has_no_threshold() {
    assert_eq!(QualityRun::default().threshold(), None);
}

mod end_to_end {
    use std::sync::Arc;

    use async_trait::async_trait;
    use pled_harness_types::{ContentBlock, Usage};

    use super::super::*;
    use crate::record::MemorySink;
    use crate::target::Reading;

    /// Answers the tasks by reading the records, until the prompt gets longer than
    /// `fails_above` tokens, where it answers wrongly (a model that degrades).
    struct Solver {
        fails_above: u64,
    }

    fn prompt_of(probe: &Probe) -> String {
        match &probe.messages[0].content[0] {
            ContentBlock::Text { text } => text.clone(),
            other => panic!("{other:?}"),
        }
    }

    /// The text of the first record containing `needle`, without its `[n] ` number.
    fn record_with(prompt: &str, needle: &str) -> String {
        prompt
            .lines()
            .find(|l| l.contains(needle))
            .and_then(|l| l.split_once("] "))
            .map(|(_, rest)| rest.to_string())
            .unwrap_or_default()
    }

    fn last_word(sentence: &str) -> String {
        sentence
            .trim_end_matches('.')
            .rsplit(' ')
            .next()
            .unwrap_or("")
            .to_string()
    }

    #[async_trait]
    impl Target for Solver {
        fn label(&self) -> String {
            "solver".into()
        }

        fn can_cut(&self) -> bool {
            true
        }

        async fn send(&self, probe: &Probe) -> Result<Reading, SendError> {
            let prompt = prompt_of(probe);
            let tokens = prompt.len() as u64 / 5;
            let question = prompt.lines().last().unwrap_or("").to_string();
            let answer = if question.contains("vault code of project") {
                let project = question
                    .rsplit("project ")
                    .next()
                    .unwrap()
                    .trim_end_matches('?');
                last_word(&record_with(
                    &prompt,
                    &format!("vault code of project {project} is"),
                ))
            } else {
                let person = question
                    .rsplit("supervisor of ")
                    .next()
                    .unwrap()
                    .trim_end_matches(" is?");
                let boss = last_word(&record_with(
                    &prompt,
                    &format!("The supervisor of {person} is"),
                ));
                let city = last_word(&record_with(&prompt, &format!("The workshop of {boss} is")));
                last_word(&record_with(
                    &prompt,
                    &format!("The telephone prefix of the city of {city} is"),
                ))
            };
            let text = if tokens > self.fails_above {
                "I do not know.".to_string()
            } else {
                format!("The answer is {answer}.")
            };
            Ok(Reading {
                usage: Usage {
                    input_tokens: tokens,
                    ..Usage::default()
                },
                ttft_ms: Some(1),
                total_ms: 1,
                text,
                reasoning: None,
            })
        }
    }

    fn opts() -> Options {
        let mut o = Options::new(5, "2026-12-11".into());
        o.quality = true;
        o.quality_seeds = 2;
        o
    }

    #[tokio::test]
    async fn the_threshold_lands_where_the_model_starts_to_fail() {
        let rec = Recorder::new(Arc::new(MemorySink::default()));
        // Window 100K tokens: fills at 25K, 50K, 75K, 90K tokens; the model fails above 60K.
        let run = run(
            &Solver {
                fails_above: 60_000,
            },
            &rec,
            &opts(),
            100_000,
            &|_| {},
        )
        .await
        .unwrap();
        assert_eq!(run.trials.len(), 4 * 2 * 2);
        for (fill, _) in super::FILLS {
            for seed in 0..2 {
                for kind in ["needle", "multi-hop"] {
                    assert!(
                        run.trials
                            .iter()
                            .any(|t| t.fill == fill && t.seed == seed && t.kind == kind)
                    );
                }
            }
        }
        let curve = run.curve();
        assert!(
            curve[0].accuracy() == 1.0 && curve[1].accuracy() == 1.0,
            "{curve:?}"
        );
        assert!(
            curve[2].accuracy() == 0.0 && curve[3].accuracy() == 0.0,
            "{curve:?}"
        );
        let t = run.threshold().unwrap();
        let tokens = t.tokens.expect("a drop was found");
        assert!(
            (45_000..=55_000).contains(&tokens),
            "{tokens}: the 50% fill"
        );
    }

    #[tokio::test]
    async fn failing_the_first_fill_keeps_the_threshold_explicitly_unknown() {
        let rec = Recorder::new(Arc::new(MemorySink::default()));
        let quality = run(&Solver { fails_above: 0 }, &rec, &opts(), 20_000, &|_| {})
            .await
            .unwrap();
        assert_eq!(quality.curve()[0].passed, 0);
        let c = crate::analyze::calibrate(&crate::measure::Measurements {
            quality: Some(quality),
            ..Default::default()
        });
        assert_eq!(c.profile.quality_threshold_tokens, None);
        assert!(c.profile.quality_source.is_none());
        assert!(c.unknown.iter().any(|u| u == "quality_threshold_tokens"));
    }

    #[tokio::test]
    async fn a_model_that_never_fails_has_no_threshold() {
        let rec = Recorder::new(Arc::new(MemorySink::default()));
        let run = run(
            &Solver {
                fails_above: u64::MAX,
            },
            &rec,
            &opts(),
            100_000,
            &|_| {},
        )
        .await
        .unwrap();
        assert_eq!(run.threshold().unwrap().tokens, None);
        assert!(
            run.trials.iter().all(|t| t.passed == Some(true)),
            "the solver must read the tasks right"
        );
    }
}
