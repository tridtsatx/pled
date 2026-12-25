use std::collections::HashSet;
use std::sync::Arc;

use pled_harness_types::{CacheGranularity, CallId, ContentBlock, Message, MidEditLoss, Role};

use super::*;

/// Every message may end a request (user-side), unless a test says otherwise.
const ENDS: [bool; 16] = [true; 16];

fn layout<'a>(tokens: &'a [u32], blocks: &'a [u32], milestones: &'a [usize]) -> Layout<'a> {
    Layout {
        context: 5 + tokens.iter().sum::<u32>(),
        shared: u32::MAX,
        sent_messages: tokens.len(),
        tokens,
        blocks,
        request_ends: &ENDS[..tokens.len()],
        cut_reuse: 1.0,
        overhead: 5,
        milestones,
    }
}

#[test]
fn a_breakpoint_reads_back_to_the_last_request_end_not_to_a_tool_call() {
    // user, assistant tool call, tool result (cut here), assistant, user.
    let tokens = [10, 7, 10, 10, 10];
    let blocks = [1; 5];
    let ends = [true, false, true, false, true];
    let l = Layout {
        context: 5 + tokens.iter().sum::<u32>(),
        shared: u32::MAX,
        sent_messages: tokens.len(),
        tokens: &tokens,
        blocks: &blocks,
        request_ends: &ends,
        cut_reuse: 1.0,
        overhead: 5,
        milestones: &[],
    };
    let anthropic = CacheGranularity::Breakpoints {
        lookback_blocks: 20,
        max_breakpoints: 4,
    };
    // The entry is the request that ended with the user message, before the tool call.
    assert_eq!(l.reusable(2, anthropic), 15);
    assert_eq!(l.reusable(2, CacheGranularity::ExactToken), 22);
}

#[test]
fn a_run_of_tool_calls_or_results_is_one_lookback_position() {
    let calls = Message::new(
        Role::Assistant,
        vec![
            ContentBlock::Text { text: "x".into() },
            ContentBlock::ToolUse {
                id: CallId::new("a"),
                name: "read".into(),
                input: serde_json::json!({}),
            },
            ContentBlock::ToolUse {
                id: CallId::new("b"),
                name: "read".into(),
                input: serde_json::json!({}),
            },
        ],
    );
    assert_eq!(lookback_positions(&calls), 2);
    let results = Message::new(
        Role::Tool,
        vec![
            ContentBlock::ToolResult {
                call_id: CallId::new("a"),
                content: "1".into(),
                is_error: false,
            },
            ContentBlock::ToolResult {
                call_id: CallId::new("b"),
                content: "2".into(),
                is_error: false,
            },
        ],
    );
    assert_eq!(lookback_positions(&results), 1);
    assert!(ends_request(&results) && !ends_request(&calls));
}

#[test]
fn a_cut_after_the_last_sent_message_does_not_break_a_best_effort_cache() {
    let mut l = layout(&[10; 5], &[1; 5], &[]);
    l.cut_reuse = 0.0;
    l.shared = 25;
    l.sent_messages = 2;
    assert_eq!(l.reusable(1, CacheGranularity::BestEffort), 0);
    assert_eq!(l.reusable(2, CacheGranularity::BestEffort), 25);
    assert_eq!(l.rewrite(3, 4, CacheGranularity::BestEffort), 26);
}

#[test]
fn the_reusable_prefix_depends_on_the_cache_granularity() {
    let tokens = [10; 5];
    let blocks = [1; 5];
    let l = layout(&tokens, &blocks, &[1]);
    assert_eq!(l.reusable(3, CacheGranularity::ExactToken), 35);
    assert_eq!(l.reusable(3, CacheGranularity::Step { tokens: 16 }), 32);
    // A best-effort cache with no cut seen reading back (share 0): the cut rewrites it
    // all; with cuts reading 40% back, the expected 40% of the prefix.
    let mut l0 = layout(&tokens, &blocks, &[1]);
    l0.cut_reuse = f64::from(
        pled_harness_types::CacheProfile {
            granularity: CacheGranularity::BestEffort,
            ..Default::default()
        }
        .cut_reuse(),
    );
    assert_eq!(l0.reusable(3, CacheGranularity::BestEffort), 0);
    assert_eq!(l0.rewrite(3, 4, CacheGranularity::BestEffort), 55 - 4);
    l0.cut_reuse = 0.4;
    assert_eq!(l0.reusable(3, CacheGranularity::BestEffort), 14);
    // A share read back below what the granularity allows caps an exact cache too.
    assert_eq!(l0.reusable(3, CacheGranularity::ExactToken), 14);
    let anthropic = CacheGranularity::Breakpoints {
        lookback_blocks: 2,
        max_breakpoints: 4,
    };
    // Near the end: within the last breakpoint's lookback.
    assert_eq!(l.reusable(3, anthropic), 35);
    // Deep: back to the milestone after message 1, or to the system prompt.
    assert_eq!(l.reusable(2, anthropic), 25);
    assert_eq!(l.reusable(1, anthropic), 5);
    // T_eff: the rest of the prompt after the cut.
    assert_eq!(l.rewrite(2, 4, anthropic), 55 - 4 - 25);
}

fn tool_call(id: &str, name: &str) -> Arc<Message> {
    Arc::new(Message::new(
        Role::Assistant,
        vec![ContentBlock::ToolUse {
            id: CallId::new(id),
            name: name.to_string(),
            input: serde_json::json!({}),
        }],
    ))
}

fn result(id: &str, chars: usize) -> Arc<Message> {
    Arc::new(Message::tool_result(
        CallId::new(id),
        "x".repeat(chars),
        false,
    ))
}

#[test]
fn candidates_skip_pinned_small_and_stubbed_results() {
    let wire = vec![
        tool_call("a", "read"),
        result("a", 8_000),
        tool_call("p", "plan"),
        result("p", 8_000),
        tool_call("s", "read"),
        result("s", 100),
        tool_call("t", "read"),
        Arc::new(Message::tool_result(
            CallId::new("t"),
            format!("{}{}", crate::compaction::STUB_PREFIX, "y".repeat(5_000)),
            false,
        )),
    ];
    let all: HashSet<CallId> = ["a", "p", "s", "t"].into_iter().map(CallId::new).collect();
    let found = candidates(&wire, &all);
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].call.as_str(), found[0].index), ("a", 1));
    assert!(found[0].removed > 1_500);
}

#[test]
fn lazy_candidates_exclude_pinned_calls_and_price_the_inner_stub() {
    let lazy = |id, name| ContentBlock::ToolUse {
        id: CallId::new(id),
        name: "tool".into(),
        input: serde_json::json!({"name": name, "input": {"query": "history lookup"}}),
    };
    let wire = [
        Arc::new(Message::new(
            Role::Assistant,
            vec![lazy("p", "skill"), lazy("s", "websearch")],
        )),
        result("p", 8_000),
        result("s", 8_000),
    ];
    let targets = HashSet::from([CallId::new("p"), CallId::new("s")]);
    let found = candidates(&wire, &targets);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].name, "websearch");
    let pruned = crate::compaction::shake_calls(&wire, &targets);
    let ContentBlock::ToolResult { content, .. } = &pruned.messages[2].content[0] else {
        panic!("missing search result");
    };
    assert!(content.contains("websearch `history lookup`"));
    assert_eq!(
        found[0].removed,
        estimate_tokens(&"x".repeat(8_000)) - estimate_tokens(content)
    );
}

#[test]
fn batches_are_the_suffixes_costed_at_their_earliest_cut() {
    let wire: Vec<Arc<Message>> = (0..10).map(|i| result(&format!("r{i}"), 4)).collect();
    let tokens = [100; 10];
    let blocks = [1; 10];
    let l = layout(&tokens, &blocks, &[]);
    let c = |id: &str, index, removed| Candidate {
        call: CallId::new(id),
        name: "read",
        index,
        removed,
    };
    let marks = [c("a", 2, 100), c("b", 5, 50), c("c", 5, 30), c("d", 8, 200)];
    let out = batches(
        &wire,
        &l,
        &marks,
        CacheGranularity::ExactToken,
        MidEditLoss::None,
    );
    let summary: Vec<(usize, u32, usize)> = out
        .iter()
        .map(|b| (b.first, b.cut.removed, marks.len() - b.start))
        .collect();
    assert_eq!(summary, vec![(8, 200, 1), (5, 280, 3), (2, 380, 4)]);
    // Exact cache: everything from the earliest cut on is rewritten, minus what it frees.
    assert_eq!(out[2].cut.rewrite, 1_005 - 380 - 205);
    // Only the winner carries its call ids.
    let calls: Vec<String> = out[1]
        .batch(&marks)
        .calls
        .iter()
        .map(|c| c.as_str().to_string())
        .collect();
    assert_eq!(calls, ["b", "c", "d"]);
}

#[test]
fn a_stub_that_would_not_shrink_is_neither_planned_nor_written() {
    // The review's case: a one-line `read` of 641 chars with a 160-char path. Its stub
    // (header, path, two 240-char excerpts, marker) is longer than the result.
    let call = Arc::new(Message::new(
        Role::Assistant,
        vec![ContentBlock::ToolUse {
            id: CallId::new("r"),
            name: "read".into(),
            input: serde_json::json!({ "path": "p".repeat(160) }),
        }],
    ));
    let wire = vec![call, result("r", 641)];
    let all: HashSet<CallId> = [CallId::new("r")].into_iter().collect();
    assert!(candidates(&wire, &all).is_empty());
    let out = crate::compaction::shake_calls(&wire, &all);
    assert_eq!(out.results, 0);
    assert!(Arc::ptr_eq(&out.messages[1], &wire[1]), "history untouched");
}

/// Costing every suffix copies no call ids: 0, 32 and 256 candidates in one history.
/// `cargo test … batches_scale -- --ignored --nocapture` prints the timings.
#[test]
#[ignore = "timing printout"]
fn batches_scale_linearly_with_the_candidates() {
    for k in [0usize, 32, 256] {
        let wire: Vec<Arc<Message>> = (0..k.max(1) * 2)
            .map(|i| result(&format!("r{i}"), 4))
            .collect();
        let tokens = vec![100u32; wire.len()];
        let blocks = vec![1u32; wire.len()];
        let ends = vec![true; wire.len()];
        let l = Layout {
            context: 5 + tokens.iter().sum::<u32>(),
            shared: u32::MAX,
            sent_messages: tokens.len(),
            tokens: &tokens,
            blocks: &blocks,
            request_ends: &ends,
            cut_reuse: 1.0,
            overhead: 5,
            milestones: &[],
        };
        let marks: Vec<Candidate> = (0..k)
            .map(|i| Candidate {
                call: CallId::new(format!("r{}", i * 2)),
                name: "read",
                index: i * 2,
                removed: 50,
            })
            .collect();
        let start = std::time::Instant::now();
        let mut n = 0;
        for _ in 0..100 {
            n += batches(
                &wire,
                &l,
                &marks,
                CacheGranularity::ExactToken,
                MidEditLoss::Rejected,
            )
            .len();
        }
        println!(
            "k={k}: {} suffixes, {:?} per call",
            n / 100,
            start.elapsed() / 100
        );
    }
}

#[test]
fn lost_reasoning_counts_only_where_the_provider_drops_it() {
    let wire = vec![
        result("a", 4_000),
        Arc::new(Message::new(
            Role::Assistant,
            vec![ContentBlock::Reasoning {
                text: "r".repeat(4_000),
                signature: None,
            }],
        )),
    ];
    let tokens = [1_000, 1_000];
    let blocks = [1, 1];
    let l = layout(&tokens, &blocks, &[]);
    let marks = [Candidate {
        call: CallId::new("a"),
        name: "read",
        index: 0,
        removed: 800,
    }];
    let kept = batches(
        &wire,
        &l,
        &marks,
        CacheGranularity::ExactToken,
        MidEditLoss::None,
    );
    assert_eq!(kept[0].cut.lost_reasoning, 0);
    let dropped = batches(
        &wire,
        &l,
        &marks,
        CacheGranularity::ExactToken,
        MidEditLoss::Rejected,
    );
    assert!(dropped[0].cut.lost_reasoning > 500);

    // `batches_all` scales lost reasoning by the route's measured token density.
    let items = [CutItem {
        index: 0,
        removed: 800,
        target: CutTarget::Tool(CallId::new("a")),
    }];
    let half = batches_all(
        &wire,
        &l,
        &items,
        CacheGranularity::ExactToken,
        MidEditLoss::Rejected,
        0.5,
    );
    let sesqui = batches_all(
        &wire,
        &l,
        &items,
        CacheGranularity::ExactToken,
        MidEditLoss::Rejected,
        1.5,
    );
    assert_eq!(
        half[0].cut.lost_reasoning,
        dropped[0].cut.lost_reasoning / 2
    );
    assert_eq!(
        sesqui[0].cut.lost_reasoning,
        (f64::from(dropped[0].cut.lost_reasoning) * 1.5) as u32
    );
}

#[test]
fn injected_candidates_report_freed_tokens_and_skip_stubs_and_notices() {
    use pled_harness_types::MessageKind;

    let task = Arc::new(
        Message::user(format!(
            "<task_finished id=\"tsk_1\" label=\"test\" exit=\"0\" duration=\"2s\">\n{}\n</task_finished>",
            "line\n".repeat(350)
        ))
        .with_kind(MessageKind::Injected)
        .hidden(),
    );
    let stub =
        Arc::new(crate::context_breakdown::marks::stub_injected_message(&task).expect("stub"));
    let notice = Arc::new(
        Message::user(format!("<notice>{}</notice>", "n".repeat(1_500)))
            .with_kind(MessageKind::Injected)
            .hidden(),
    );
    let reply = |t: &str| {
        Arc::new(Message::new(
            Role::Assistant,
            vec![ContentBlock::Text { text: t.into() }],
        ))
    };
    let wire = vec![task.clone(), stub.clone(), notice, reply("r1"), reply("r2")];
    let rows: Vec<(u64, Arc<Message>)> = wire
        .iter()
        .enumerate()
        .map(|(i, m)| (10 + i as u64, m.clone()))
        .collect();
    let found = injected_candidates(&wire, &rows);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].index, 0);
    assert_eq!(found[0].target, CutTarget::Injected(10));
    assert_eq!(
        found[0].removed,
        task.estimate_tokens() - stub.estimate_tokens()
    );
}
