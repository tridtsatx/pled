use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use pled_harness_types::{CallId, ContentBlock, Message, Role};
use serde_json::json;

use super::*;
use crate::compaction::compaction_tests::SUMMARY;
use crate::compaction::pinned::PINNED_MARKER;

struct MockSummarizer {
    reply: Result<String, String>,
    seen: Mutex<Vec<String>>,
}

impl MockSummarizer {
    fn ok(text: &str) -> Self {
        Self {
            reply: Ok(text.to_string()),
            seen: Mutex::new(Vec::new()),
        }
    }

    fn failing() -> Self {
        Self {
            reply: Err("boom".to_string()),
            seen: Mutex::new(Vec::new()),
        }
    }

    fn calls(&self) -> usize {
        self.seen.lock().unwrap().len()
    }

    fn last_prompt(&self) -> String {
        self.seen
            .lock()
            .unwrap()
            .last()
            .cloned()
            .unwrap_or_default()
    }
}

#[async_trait]
impl Summarizer for MockSummarizer {
    async fn summarize(&self, request: Vec<Message>) -> Result<String, CoreError> {
        self.seen.lock().unwrap().push(request[0].text());
        self.reply.clone().map_err(CoreError::Invalid)
    }
}

/// `n` turns of user + assistant tool call + 8000-char (~2000 token) bash result.
fn history(n: usize) -> Vec<Arc<Message>> {
    let mut msgs = Vec::new();
    for i in 0..n {
        let id = CallId::generate();
        msgs.push(Arc::new(Message::user(format!("do step {i}"))));
        msgs.push(Arc::new(Message::new(
            Role::Assistant,
            vec![ContentBlock::ToolUse {
                id: id.clone(),
                name: "bash".into(),
                input: json!({"command": format!("cmd {i}")}),
            }],
        )));
        msgs.push(Arc::new(Message::tool_result(id, "o".repeat(8_000), false)));
    }
    msgs
}

fn cfg(window: u32) -> PipelineConfig {
    PipelineConfig {
        context_window: window,
        threshold: 0.8,
        target_ratio: 0.4,
        keep_recent_turns: 6,
        keep_recent_messages: 4,
        overhead_tokens: 0,
        force: false,
        require_gain: false,
        must_fit: true,
    }
}

fn input(messages: Vec<Arc<Message>>, previous: Option<&str>) -> PipelineInput {
    PipelineInput {
        messages,
        previous_summary: previous.map(str::to_string),
        pinned: vec!["## Current plan (verbatim)\n[~] 1 (active): ship it".to_string()],
    }
}

#[tokio::test]
async fn below_threshold_is_a_noop() {
    let s = MockSummarizer::ok("unused");
    let out = run(input(history(3), None), &cfg(1_000_000), &s).await;
    assert_eq!(out.method, None);
    assert_eq!(out.messages.len(), 9);
    assert_eq!(out.tokens_before, out.tokens_after);
    assert_eq!(s.calls(), 0);
}

#[tokio::test]
async fn shake_alone_is_enough_and_second_round_shrinks_k() {
    let s = MockSummarizer::ok("unused");
    let cfg = cfg(28_000);
    let out = run(input(history(12), None), &cfg, &s).await;
    assert_eq!(out.method, Some(CompactionMethod::Shake));
    assert_eq!(
        s.calls(),
        0,
        "no model call when shake gets under threshold"
    );
    assert_eq!(out.folded, 0);
    assert_eq!(
        out.rounds, 2,
        "over target after round 1 -> K halved, shake retried"
    );
    assert!(out.tokens_after <= (28_000f32 * 0.4) as u32);
    assert_eq!(out.messages.len(), 36);
    assert!(out.tokens_after < out.tokens_before);
}

#[tokio::test]
async fn summary_stage_folds_older_part_and_attaches_pinned() {
    let s = MockSummarizer::ok(&SUMMARY.replace("keep going", "\"never touch main\""));
    // A window the kept tail fits in beside the reply (`a_tail_too_big_to_send…`).
    let mut cfg = cfg(20_000);
    cfg.threshold = 0.5;
    let out = run(input(history(12), None), &cfg, &s).await;
    assert_eq!(out.method, Some(CompactionMethod::Summary));
    assert_eq!(s.calls(), 1);
    assert!(!out.summary_failed);
    // Six unshaken 2,000-token results are over the 10,000-token ceiling on their own,
    // so the kept messages halve down to one. The cut then stops at the oldest recent
    // mutating result inside the lookback (every `bash` call counts: five results) and
    // moves back to its tool call. (Only an automatic fold gives that rescue up to fit.)
    assert_eq!(out.folded, 22);
    assert_eq!(out.messages.len(), 14);
    assert_eq!(out.messages[0].role, Role::Assistant);
    assert!(out.messages[0].has_tool_uses());
    assert_eq!(out.messages[1].role, Role::Tool);

    let summary = out.summary.expect("summary");
    assert!(summary.contains("never touch main"));
    assert!(summary.contains(PINNED_MARKER));
    assert!(summary.contains("ship it"));

    let prompt = s.last_prompt();
    for section in [
        "Goal & user constraints",
        "Decisions made & why",
        "Files touched",
        "Commands run & outcomes",
        "Open problems / next steps",
        "Facts learned about the codebase",
    ] {
        assert!(prompt.contains(section), "missing section {section}");
    }
    assert!(!prompt.contains("<previous-summary>"));
    assert!(prompt.contains("do step 0"));
}

#[tokio::test]
async fn existing_summary_is_updated_without_stale_pins() {
    let s = MockSummarizer::ok(SUMMARY);
    let prev = format!("OLD BODY{PINNED_MARKER}STALE PIN");
    let out = run(input(history(12), Some(&prev)), &cfg(10_000), &s).await;
    assert_eq!(out.method, Some(CompactionMethod::Summary));
    let prompt = s.last_prompt();
    assert!(prompt.contains("<previous-summary>\nOLD BODY\n</previous-summary>"));
    assert!(prompt.contains("UPDATE the previous summary"));
    assert!(!prompt.contains("STALE PIN"));
    let summary = out.summary.expect("summary");
    assert!(summary.starts_with(SUMMARY));
    assert!(!summary.contains("STALE PIN"));
    assert!(summary.contains("ship it"));
}

#[tokio::test]
async fn summary_failure_falls_back_to_digest_without_error() {
    let s = MockSummarizer::failing();
    let out = run(input(history(12), None), &cfg(10_000), &s).await;
    assert!(out.summary_failed);
    assert_eq!(out.method, Some(CompactionMethod::Shake));
    assert!(out.folded > 0);
    let summary = out.summary.expect("digest summary");
    assert!(summary.contains("Automatic digest"));
    assert!(summary.contains("`cmd 0` -> ok"));
    assert!(
        summary.contains("ship it"),
        "pinned data survives the fallback"
    );
    assert!(out.tokens_after < out.tokens_before);
}

#[tokio::test]
async fn empty_summary_counts_as_failure() {
    let s = MockSummarizer::ok("   ");
    let out = run(input(history(12), None), &cfg(10_000), &s).await;
    assert!(out.summary_failed);
}

#[tokio::test]
async fn forced_run_summarises_even_below_threshold() {
    let s = MockSummarizer::ok(SUMMARY);
    let mut cfg = cfg(1_000_000);
    cfg.force = true;
    let out = run(input(history(6), None), &cfg, &s).await;
    assert_eq!(out.method, Some(CompactionMethod::Summary));
    assert_eq!(s.calls(), 1);
}

/// Six large text messages, all within the kept tail, over the window: shake has no
/// tool result to stub and nothing is older than the tail. The compaction still has to
/// fit the window, so it folds into the tail, down to the last message.
#[tokio::test]
async fn a_tail_too_big_to_send_is_folded_too() {
    let s = MockSummarizer::ok(SUMMARY);
    let mut cfg = cfg(10_000);
    cfg.keep_recent_messages = 6;
    let messages: Vec<Arc<Message>> = (0..6)
        .map(|i| {
            Arc::new(if i % 2 == 0 {
                Message::user("u".repeat(8_000))
            } else {
                Message::assistant_text("a".repeat(8_000))
            })
        })
        .collect();
    let out = run(input(messages, None), &cfg, &s).await;
    assert_eq!(out.folded, 5, "{out:?}");
    assert_eq!(s.calls(), 1);
    assert!(out.tokens_after < out.tokens_before);
}

/// The review's other case: the six large messages fit the window (so the fold above
/// does not apply) but sit over the ceiling. The summary alone cannot bring the prompt
/// under it while the kept tail is that big: the fold goes into the tail until the
/// compacted prompt fits, instead of paying for an empty prefix every step.
#[tokio::test]
async fn a_kept_tail_over_the_ceiling_is_folded_into() {
    let s = MockSummarizer::ok(SUMMARY);
    let mut cfg = cfg(20_000);
    cfg.threshold = 0.5;
    cfg.keep_recent_messages = 6;
    let messages: Vec<Arc<Message>> = (0..6)
        .map(|i| {
            Arc::new(if i % 2 == 0 {
                Message::user("u".repeat(8_000))
            } else {
                Message::assistant_text("a".repeat(8_000))
            })
        })
        .collect();
    // 6 x 2,000 tokens = 12,000: under the window less its reply room, over 10,000.
    let out = run(input(messages, None), &cfg, &s).await;
    assert_eq!(s.calls(), 1);
    assert_eq!(out.method, Some(CompactionMethod::Summary));
    assert!(out.folded >= 3, "{out:?}");
    assert!(out.tokens_after <= 10_000, "{out:?}");
}

/// An automatic compaction does not pay for a summary of a span smaller than any
/// summary: nothing is asked and nothing is rewritten. `/compact` still folds.
#[tokio::test]
async fn a_span_smaller_than_any_summary_is_not_folded_unless_asked() {
    let s = MockSummarizer::ok(SUMMARY);
    let mut cfg = cfg(1_000_000);
    cfg.force = true;
    cfg.keep_recent_messages = 1;
    let messages: Vec<Arc<Message>> = vec![
        Arc::new(Message::user("hi")),
        Arc::new(Message::assistant_text("hello")),
        Arc::new(Message::user("go on")),
    ];
    cfg.require_gain = true;
    let out = run(input(messages.clone(), None), &cfg, &s).await;
    assert_eq!((out.method, out.folded, s.calls()), (None, 0, 0));
    cfg.require_gain = false;
    let out = run(input(messages, None), &cfg, &s).await;
    assert_eq!(
        (out.method, out.folded, s.calls()),
        (Some(CompactionMethod::Summary), 2, 1)
    );
}

/// The economy's hard-ceiling run on a 128k window (ceiling 102.4k, system prompt and
/// tools 15k).
fn ceiling_cfg() -> PipelineConfig {
    PipelineConfig {
        context_window: 128_000,
        threshold: 0.8,
        target_ratio: 0.4,
        keep_recent_turns: 6,
        keep_recent_messages: 6,
        overhead_tokens: 15_000,
        force: false,
        require_gain: true,
        must_fit: true,
    }
}

fn bash_call(messages: &mut Vec<Arc<Message>>, tokens: usize) {
    let id = CallId::generate();
    messages.push(Arc::new(Message::new(
        Role::Assistant,
        vec![ContentBlock::ToolUse {
            id: id.clone(),
            name: "bash".into(),
            input: json!({"command": "cargo test"}),
        }],
    )));
    messages.push(Arc::new(Message::tool_result(
        id,
        "o".repeat(tokens * 4),
        false,
    )));
}

/// One long user turn: the request, 3k tokens of older work, then 13 messages holding
/// six `bash` results of ~14.7k tokens (88k): 106k with the prompt, over the ceiling.
fn long_turn_of_big_bash_results() -> Vec<Arc<Message>> {
    let mut messages = vec![
        Arc::new(Message::user("fix the flaky test")),
        Arc::new(Message::assistant_text("a".repeat(12_000))),
        Arc::new(Message::assistant_text("let me run the suite")),
    ];
    for _ in 0..6 {
        bash_call(&mut messages, 14_700);
    }
    messages
}

/// The mutating-result rescue keeps the last 13 messages (every `bash` result counts), so
/// the old fold took 3 messages (2-3k tokens) off a 106k prompt and left it over the
/// ceiling: forced again at the next step, a summary paid for each time. The fold gives
/// the rescue up and aims at the target, not just under the ceiling.
#[tokio::test]
async fn a_rescued_tail_over_the_ceiling_is_given_up_to_fit() {
    let s = MockSummarizer::ok(SUMMARY);
    let cfg = ceiling_cfg();
    let messages = long_turn_of_big_bash_results();
    let preview = prepare(&messages, None, &cfg, Density(1.0));
    assert!(preview.folded > 3, "{}", preview.folded);
    let prompt = preview.compacted_prompt(cfg.overhead_tokens, &[]);
    assert!(prompt <= cfg.target_tokens(), "{prompt}");

    let out = run(input(messages.clone(), None), &cfg, &s).await;
    assert_eq!(out.method, Some(CompactionMethod::Summary));
    assert_eq!(out.folded, preview.folded);
    assert_eq!(s.calls(), 1);
    assert!(out.tokens_before > cfg.threshold_tokens(), "{out:?}");
    assert!(out.tokens_after <= cfg.target_tokens(), "{out:?}");
    // The request being executed is still told to the summarizer.
    assert!(s.last_prompt().contains("fix the flaky test"));
}

/// No tail of the history fits under the ceiling beside the prompt: the automatic fold
/// is not made (no summary is paid for, nothing is rewritten) so the caller can say it
/// is stuck. A `/compact` still folds what it can.
#[tokio::test]
async fn no_fold_is_paid_for_when_no_tail_fits_under_the_ceiling() {
    let s = MockSummarizer::ok(SUMMARY);
    let cfg = ceiling_cfg();
    let mut messages = vec![
        Arc::new(Message::user("dump the whole log")),
        Arc::new(Message::assistant_text("a".repeat(12_000))),
    ];
    // The last call alone is 100k tokens: 115k with the prompt, whatever is folded.
    bash_call(&mut messages, 100_000);
    let out = run(input(messages.clone(), None), &cfg, &s).await;
    assert_eq!((out.method, out.folded, s.calls()), (None, 0, 0), "{out:?}");

    let manual = PipelineConfig {
        require_gain: false,
        force: true,
        ..cfg
    };
    let out = run(input(messages, None), &manual, &s).await;
    assert_eq!(out.method, Some(CompactionMethod::Summary), "{out:?}");
    assert!(out.folded > 0);
}

/// A hard cap that went through `f32` as `cap / window` is the same cap again: `f32`
/// math on `window * threshold` lands a token short (100,005 of 200,000), and the gate
/// then called a run over the cap "below" it.
#[test]
fn the_threshold_is_the_whole_token_cap_it_came_from() {
    for (window, cap) in [
        (200_000_u32, 100_005_u32),
        (128_000, 128_008),
        (200_000, 100_014),
    ] {
        let cfg = PipelineConfig {
            context_window: window,
            threshold: cap as f32 / window as f32,
            ..cfg(window)
        };
        assert_eq!(cfg.threshold_tokens(), cap);
    }
}

#[test]
fn empty_sections_and_locally_truncated_documents_cannot_replace_history() {
    for invalid in [
        SUMMARY.replace("- keep going", ""),
        SUMMARY.replace("- keep going", "(none)"),
        SUMMARY.trim_end_matches("(none)").to_string(),
        SUMMARY.replace("keep going", &"x".repeat(SUMMARY_BODY_CAP)),
    ] {
        assert!(usable_summary(invalid).is_err());
    }
}

#[test]
fn round_bound_is_log2_of_k_plus_one() {
    assert_eq!(max_rounds(0), 1);
    assert_eq!(max_rounds(1), 1);
    assert_eq!(max_rounds(2), 2);
    assert_eq!(max_rounds(3), 2);
    assert_eq!(max_rounds(6), 3);
    assert_eq!(max_rounds(8), 4);
}

#[tokio::test]
async fn an_unreachable_target_halves_k_down_to_one_and_stops() {
    let s = MockSummarizer::ok(SUMMARY);
    let mut cfg = cfg(2_000);
    cfg.target_ratio = 0.01;
    let out = run(input(history(12), None), &cfg, &s).await;
    // K: 6 -> 3 -> 1, then the loop has nothing left to halve.
    assert_eq!(out.rounds, max_rounds(cfg.keep_recent_turns));
    assert_eq!(out.rounds, 3);
}

#[tokio::test]
async fn k_of_one_gets_a_single_round() {
    let s = MockSummarizer::ok(SUMMARY);
    let mut cfg = cfg(2_000);
    cfg.target_ratio = 0.01;
    cfg.keep_recent_turns = 1;
    let out = run(input(history(12), None), &cfg, &s).await;
    assert_eq!(out.rounds, 1);
}

#[test]
fn summary_renders_inner_arguments_without_rewriting_provider_history() {
    let id = CallId::generate();
    let envelope = json!({"name": "skill", "input": {"name": "review"}});
    let mut history = crate::agent::History::default();
    history.push(Message::new(
        Role::Assistant,
        vec![ContentBlock::ToolUse {
            id: id.clone(),
            name: "tool".into(),
            input: envelope.clone(),
        }],
    ));
    history.push(Message::tool_result(id, "instructions", false));
    let summary = build_summary_request(None, &history.messages);
    assert!(
        summary[0]
            .text()
            .contains(r#"[Tool call] skill {"name":"review"}"#)
    );
    let wire = history.for_model();
    let (_, name, input) = wire[0].tool_uses().next().unwrap();
    assert_eq!((name, input), ("tool", &envelope));
}

#[test]
fn a_non_dispatcher_or_missing_inner_name_keeps_its_arguments() {
    let msg = Arc::new(Message::new(
        Role::Assistant,
        vec![
            ContentBlock::ToolUse {
                id: CallId::generate(),
                name: "skill".into(),
                input: json!({"name":"review"}),
            },
            ContentBlock::ToolUse {
                id: CallId::generate(),
                name: "tool".into(),
                input: json!({"name":42}),
            },
        ],
    ));
    let text = render_transcript(&[msg]);
    assert!(text.contains(r#"[Tool call] skill {"name":"review"}"#));
    assert!(text.contains(r#"[Tool call] tool {"name":42}"#));
}

#[test]
fn render_transcript_caps_tool_results() {
    let rendered = render_transcript(&history(1));
    assert!(rendered.contains("[User]\ndo step 0"));
    assert!(rendered.contains("[Tool call] bash"));
    assert!(rendered.contains("[Tool result]"));
    assert!(rendered.len() < 4_000);
}
