use super::*;
use pled_harness_types::{AgentId, ExplainLevel};
use std::time::{Duration, Instant};

#[test]
fn test_transcript_reset_and_prepend() {
    let mut t = Transcript::<()>::new(5);
    let items = vec![
        TranscriptItem {
            seq: 1,
            agent: AgentId::main(),
            ts_ms: 100,
            kind: TranscriptKind::User {
                text: "hello".into(),
            },
        },
        TranscriptItem {
            seq: 2,
            agent: AgentId::main(),
            ts_ms: 200,
            kind: TranscriptKind::Assistant {
                text: "world".into(),
                complete: true,
            },
        },
    ];
    t.reset(items, true);
    assert_eq!(t.cells.len(), 2);
    assert_eq!(t.cells[0].id, 1);
    assert_eq!(t.cells[1].id, 2);
    assert!(t.has_more_history);

    let older = vec![TranscriptItem {
        seq: 0,
        agent: AgentId::main(),
        ts_ms: 50,
        kind: TranscriptKind::User {
            text: "older".into(),
        },
    }];
    t.prepend(older, false);
    assert_eq!(t.cells.len(), 3);
    assert_eq!(t.cells[0].id, 0);
    assert_eq!(t.cells[1].id, 1);
    assert_eq!(t.cells[2].id, 2);
    assert!(!t.has_more_history);
}

#[test]
fn streamed_text_is_available_without_a_timer() {
    let mut t = Transcript::<()>::new(10);

    let live_item = TranscriptItem {
        seq: 10,
        agent: AgentId::main(),
        ts_ms: 500,
        kind: TranscriptKind::Assistant {
            text: "Hello".into(),
            complete: false,
        },
    };
    t.upsert(live_item);
    assert_eq!(t.live_cell, Some(10));
    match &t.cells[0].kind {
        CellKind::Item(TranscriptKind::Assistant { text, complete }) => {
            assert_eq!(text, "Hello");
            assert!(!complete);
        }
        _ => panic!("unexpected cell kind"),
    }

    t.push_delta(10, " there", false);
    match &t.cells[0].kind {
        CellKind::Item(TranscriptKind::Assistant { text, .. }) => {
            assert_eq!(text, "Hello there");
        }
        _ => panic!("unexpected cell kind"),
    }
}

#[test]
fn test_enforce_cap_retains_live_cell() {
    let mut t = Transcript::<()>::new(2);

    t.upsert(TranscriptItem {
        seq: 1,
        agent: AgentId::main(),
        ts_ms: 1,
        kind: TranscriptKind::User { text: "1".into() },
    });
    t.upsert(TranscriptItem {
        seq: 2,
        agent: AgentId::main(),
        ts_ms: 2,
        kind: TranscriptKind::User { text: "2".into() },
    });
    // Add third item which is live
    t.upsert(TranscriptItem {
        seq: 3,
        agent: AgentId::main(),
        ts_ms: 3,
        kind: TranscriptKind::Assistant {
            text: "3".into(),
            complete: false,
        },
    });

    assert_eq!(t.cells.len(), 2);
    assert_eq!(t.cells[0].id, 2);
    assert_eq!(t.cells[1].id, 3);
    assert_eq!(t.live_cell, Some(3));
}

#[test]
fn cap_does_not_evict_the_new_tail_to_make_room_for_a_pinned_live_cell() {
    let mut t = Transcript::<()>::new(1);
    t.upsert(TranscriptItem {
        seq: 1,
        agent: AgentId::main(),
        ts_ms: 1,
        kind: TranscriptKind::Assistant {
            text: String::new(),
            complete: false,
        },
    });
    t.upsert(TranscriptItem {
        seq: 2,
        agent: AgentId::main(),
        ts_ms: 2,
        kind: TranscriptKind::User {
            text: "tail".into(),
        },
    });

    assert_eq!(
        t.cells.iter().map(|cell| cell.id).collect::<Vec<_>>(),
        vec![1, 2]
    );
    assert_eq!(t.live_cell, Some(1));
}

#[test]
fn prepend_over_cap_advances_history_and_keeps_the_live_tail() {
    let mut t = Transcript::<()>::new(3);
    for seq in 10..=11 {
        t.upsert(TranscriptItem {
            seq,
            agent: AgentId::main(),
            ts_ms: seq,
            kind: TranscriptKind::User {
                text: seq.to_string(),
            },
        });
    }
    t.upsert(TranscriptItem {
        seq: 12,
        agent: AgentId::main(),
        ts_ms: 12,
        kind: TranscriptKind::Assistant {
            text: String::new(),
            complete: false,
        },
    });

    let shift = t.prepend(
        (7..=9)
            .map(|seq| TranscriptItem {
                seq,
                agent: AgentId::main(),
                ts_ms: seq,
                kind: TranscriptKind::User {
                    text: seq.to_string(),
                },
            })
            .collect(),
        false,
    );

    assert_eq!(shift, 3);
    assert_eq!(
        t.cells.iter().map(|cell| cell.id).collect::<Vec<_>>(),
        vec![7, 8, 9, 12]
    );
    assert_eq!(t.oldest_seq(), Some(7));
    assert_eq!(t.live_cell, Some(12));
}

#[test]
fn a_late_update_cannot_resurrect_an_evicted_cell() {
    let mut t = Transcript::<()>::new(2);
    for seq in 1..=3 {
        t.upsert(TranscriptItem {
            seq,
            agent: AgentId::main(),
            ts_ms: seq,
            kind: TranscriptKind::User {
                text: seq.to_string(),
            },
        });
    }

    t.upsert(TranscriptItem {
        seq: 1,
        agent: AgentId::main(),
        ts_ms: 4,
        kind: TranscriptKind::Notice {
            level: pled_harness_types::ToastLevel::Info,
            text: "late".into(),
        },
    });

    assert_eq!(
        t.cells.iter().map(|cell| cell.id).collect::<Vec<_>>(),
        vec![2, 3]
    );
}

#[test]
fn a_late_update_cannot_resurrect_a_tail_evicted_by_pagination() {
    let mut t = Transcript::<()>::new(3);
    for seq in 10..=12 {
        t.upsert(TranscriptItem {
            seq,
            agent: AgentId::main(),
            ts_ms: seq,
            kind: TranscriptKind::User {
                text: seq.to_string(),
            },
        });
    }
    t.prepend(
        (7..=9)
            .map(|seq| TranscriptItem {
                seq,
                agent: AgentId::main(),
                ts_ms: seq,
                kind: TranscriptKind::User {
                    text: seq.to_string(),
                },
            })
            .collect(),
        false,
    );
    t.upsert(TranscriptItem {
        seq: 11,
        agent: AgentId::main(),
        ts_ms: 11,
        kind: TranscriptKind::Notice {
            level: pled_harness_types::ToastLevel::Info,
            text: "late".into(),
        },
    });

    assert_eq!(
        t.cells.iter().map(|cell| cell.id).collect::<Vec<_>>(),
        vec![7, 8, 9]
    );
}

#[test]
fn test_turn_ended_stats_attached() {
    use crate::state::ClientState;
    use pled_harness_types::stream::Usage;
    use pled_harness_types::{Config, Event, TurnStop};

    let mut state: ClientState = ClientState::new(Config::default(), "0.1.0".into());
    let now = Instant::now();

    // Start turn
    state.apply_event(
        1,
        Event::TurnStarted {
            agent: AgentId::main(),
            turn: pled_harness_types::TurnId::new("trn_1"),
        },
        now,
    );

    // Assistant item added
    state.apply_event(
        2,
        Event::ItemAdded(TranscriptItem {
            seq: 2,
            agent: AgentId::main(),
            ts_ms: 1000,
            kind: TranscriptKind::Assistant {
                text: "Hello world".into(),
                complete: true,
            },
        }),
        now,
    );

    let initial_version = state.transcript.cells[0].version;
    assert_eq!(state.transcript.cells[0].stats, None);

    // Turn ended 2 seconds later with usage
    let later = now + Duration::from_secs(2);
    state.apply_event(
        3,
        Event::TurnEnded {
            agent: AgentId::main(),
            turn: pled_harness_types::TurnId::new("trn_1"),
            usage: Some(Usage {
                input_tokens: 500,
                output_tokens: 100,
                reasoning_tokens: 0,
                cache_read_tokens: 0,
                cache_write_tokens: 0,
            }),
            stop: TurnStop::Completed,
        },
        later,
    );

    let cell = &state.transcript.cells[0];
    assert!(cell.stats.is_some());
    let stats = cell.stats.unwrap().render();
    assert!(stats.contains("2.0s"));
    assert_eq!(cell.version, initial_version + 1);
}

#[test]
fn test_turn_ended_zero_tokens_no_stats() {
    use crate::state::ClientState;
    use pled_harness_types::stream::Usage;
    use pled_harness_types::{Config, Event, TurnStop};

    let mut state: ClientState = ClientState::new(Config::default(), "0.1.0".into());
    let now = Instant::now();

    state.apply_event(
        1,
        Event::ItemAdded(TranscriptItem {
            seq: 1,
            agent: AgentId::main(),
            ts_ms: 1000,
            kind: TranscriptKind::Assistant {
                text: "Hello".into(),
                complete: true,
            },
        }),
        now,
    );

    state.apply_event(
        2,
        Event::TurnEnded {
            agent: AgentId::main(),
            turn: pled_harness_types::TurnId::new("trn_1"),
            usage: Some(Usage {
                input_tokens: 500,
                output_tokens: 0,
                reasoning_tokens: 0,
                cache_read_tokens: 0,
                cache_write_tokens: 0,
            }),
            stop: TurnStop::Completed,
        },
        now,
    );

    assert_eq!(state.transcript.cells[0].stats, None);
}

#[test]
fn test_reset_keeps_the_daemon_page_whole() {
    let mut t = Transcript::<()>::new(500);
    let items: Vec<TranscriptItem> = (0..150)
        .map(|i| TranscriptItem {
            seq: i,
            agent: AgentId::main(),
            ts_ms: i * 10,
            kind: TranscriptKind::User {
                text: format!("msg {i}"),
            },
        })
        .collect();

    // The daemon bounds the page it sends and says whether anything older exists;
    // the client keeps that page whole rather than capping it again.
    t.reset(items, false);
    assert_eq!(t.cells.len(), 150);
    assert!(!t.has_more_history);
    assert_eq!(t.cells.front().map(|c| c.id), Some(0));
    assert_eq!(t.cells.back().map(|c| c.id), Some(149));
}

#[test]
fn switching_the_live_cell_does_not_move_text_between_cells() {
    use pled_harness_types::{AgentId, TranscriptItem, TranscriptKind};

    let mut t = Transcript::<()>::new(64);
    let agent = AgentId::main();

    t.upsert(TranscriptItem {
        seq: 1,
        agent: agent.clone(),
        ts_ms: 0,
        kind: TranscriptKind::Reasoning {
            text: String::new(),
            complete: false,
        },
    });
    t.push_delta(1, "weighing the options", true);

    t.upsert(TranscriptItem {
        seq: 2,
        agent: agent.clone(),
        ts_ms: 1,
        kind: TranscriptKind::Assistant {
            text: String::new(),
            complete: false,
        },
    });
    t.push_delta(2, "No game running, safe to build.", false);

    let reasoning = t
        .cells
        .iter()
        .find(|c| c.id == 1)
        .map(|c| c.kind.clone())
        .expect("reasoning cell");
    let answer = t
        .cells
        .iter()
        .find(|c| c.id == 2)
        .map(|c| c.kind.clone())
        .expect("answer cell");

    match reasoning {
        CellKind::Item(TranscriptKind::Reasoning { text, .. }) => {
            assert_eq!(text, "weighing the options");
        }
        other => panic!("the reasoning cell was rewritten: {other:?}"),
    }
    match answer {
        CellKind::Item(TranscriptKind::Assistant { text, .. }) => {
            assert_eq!(text, "No game running, safe to build.");
        }
        other => panic!("expected an answer cell, got {other:?}"),
    }
}

#[test]
fn a_delta_for_an_unknown_cell_is_ignored_and_leaves_the_live_cell_alone() {
    use pled_harness_types::{AgentId, TranscriptItem, TranscriptKind};

    let mut t = Transcript::<()>::new(64);
    t.upsert(TranscriptItem {
        seq: 7,
        agent: AgentId::main(),
        ts_ms: 0,
        kind: TranscriptKind::Assistant {
            text: String::new(),
            complete: false,
        },
    });
    t.push_delta(7, "hello", false);
    t.push_delta(999, "stray", false);

    assert_eq!(t.cells.len(), 1);
    match &t.cells[0].kind {
        CellKind::Item(TranscriptKind::Assistant { text, .. }) => assert_eq!(text, "hello"),
        other => panic!("unexpected cell {other:?}"),
    }
}

fn tool_item(seq: u64, agent: &AgentId) -> TranscriptItem {
    TranscriptItem {
        seq,
        agent: agent.clone(),
        ts_ms: seq,
        kind: TranscriptKind::ToolCall {
            call_id: pled_harness_types::CallId::new(format!("call_{seq}")),
            name: "bash".into(),
            title: "bash echo".into(),
            intent: None,
            status: pled_harness_types::ToolStatus::Running,
            preview: String::new(),
            diff: None,
            duration_ms: None,
            task: None,
        },
    }
}

#[test]
fn a_tool_cell_lands_after_the_answer_text_it_follows_on_the_wire() {
    let mut t = Transcript::<()>::new(64);
    let agent = AgentId::main();

    t.upsert(TranscriptItem {
        seq: 1,
        agent: agent.clone(),
        ts_ms: 0,
        kind: TranscriptKind::Assistant {
            text: String::new(),
            complete: false,
        },
    });
    t.push_delta(1, "part one", false);

    t.upsert(tool_item(2, &agent));

    assert_eq!(t.cells.len(), 2);
    assert_eq!(t.cells[0].id, 1);
    assert_eq!(t.cells[1].id, 2);
    match &t.cells[0].kind {
        CellKind::Item(TranscriptKind::Assistant { text, .. }) => {
            assert_eq!(text, "part one");
        }
        other => panic!("unexpected cell {other:?}"),
    }
}

/// Deltas that arrive after the tool cell still belong to the answer cell
/// above it — the tool keeps its position and the answer keeps growing.
#[test]
fn deltas_after_a_tool_cell_still_reach_the_answer_above_it() {
    let mut t = Transcript::<()>::new(64);
    let agent = AgentId::main();

    t.upsert(TranscriptItem {
        seq: 1,
        agent: agent.clone(),
        ts_ms: 0,
        kind: TranscriptKind::Assistant {
            text: String::new(),
            complete: false,
        },
    });
    t.push_delta(1, "part one", false);
    t.upsert(tool_item(2, &agent));

    t.push_delta(1, " and part two", false);

    assert_eq!(t.cells.len(), 2);
    assert_eq!(t.cells[0].id, 1);
    assert_eq!(t.cells[1].id, 2);
    match &t.cells[0].kind {
        CellKind::Item(TranscriptKind::Assistant { text, .. }) => {
            assert_eq!(text, "part one and part two");
        }
        other => panic!("unexpected cell {other:?}"),
    }
}

#[test]
fn completed_text_replaces_deltas_and_ignores_late_chunks() {
    let mut t = Transcript::<()>::new(64);
    let agent = AgentId::main();

    t.upsert(TranscriptItem {
        seq: 1,
        agent: agent.clone(),
        ts_ms: 0,
        kind: TranscriptKind::Assistant {
            text: String::new(),
            complete: false,
        },
    });
    t.push_delta(1, "part one", false);
    t.upsert(TranscriptItem {
        seq: 1,
        agent: agent.clone(),
        ts_ms: 1,
        kind: TranscriptKind::Assistant {
            text: "part one".into(),
            complete: true,
        },
    });
    t.push_delta(1, "late", false);

    t.push_cell(tool_cell(2, "done"));

    assert_eq!(t.cells.len(), 2);
    assert_eq!(t.cells[0].id, 1);
    assert!(
        is_client_id(t.cells[1].id),
        "a client row carries a client id, never a daemon seq"
    );
    match &t.cells[0].kind {
        CellKind::Item(TranscriptKind::Assistant { text, complete }) => {
            assert_eq!(text, "part one");
            assert!(complete);
        }
        other => panic!("unexpected cell {other:?}"),
    }
}

#[test]
fn updating_an_existing_cell_does_not_reorder_or_lose_text() {
    let mut t = Transcript::<()>::new(64);
    let agent = AgentId::main();

    t.upsert(TranscriptItem {
        seq: 1,
        agent: agent.clone(),
        ts_ms: 0,
        kind: TranscriptKind::Assistant {
            text: String::new(),
            complete: false,
        },
    });
    t.push_delta(1, "part one", false);
    t.upsert(tool_item(2, &agent));
    assert_eq!(t.cells.len(), 2);

    t.push_delta(1, " more", false);

    let mut updated = tool_item(2, &agent);
    updated.kind = TranscriptKind::ToolCall {
        call_id: pled_harness_types::CallId::new("call_2"),
        name: "bash".into(),
        title: "bash echo".into(),
        intent: None,
        status: pled_harness_types::ToolStatus::Ok,
        preview: "done".into(),
        diff: None,
        duration_ms: Some(10),
        task: None,
    };
    t.upsert(updated);

    assert_eq!(t.cells.len(), 2);
    assert_eq!(t.cells[0].id, 1);
    assert_eq!(t.cells[1].id, 2);
    match &t.cells[0].kind {
        CellKind::Item(TranscriptKind::Assistant { text, .. }) => {
            assert_eq!(text, "part one more");
        }
        other => panic!("unexpected cell {other:?}"),
    }
    match &t.cells[1].kind {
        CellKind::Item(TranscriptKind::ToolCall {
            preview, status, ..
        }) => {
            assert_eq!(preview, "done");
            assert_eq!(*status, pled_harness_types::ToolStatus::Ok);
        }
        other => panic!("unexpected cell {other:?}"),
    }
}

fn tool_cell(id: u64, preview: &str) -> Cell {
    Cell {
        id,
        kind: CellKind::Item(pled_harness_types::TranscriptKind::ToolCall {
            call_id: pled_harness_types::CallId::new(format!("call_{id}")),
            name: "bash".into(),
            title: "bash echo".into(),
            intent: None,
            status: pled_harness_types::ToolStatus::Ok,
            preview: preview.to_string(),
            diff: None,
            duration_ms: Some(10),
            task: None,
        }),
        version: 0,
        ts_ms: id,
        stats: None,
        perm_explain: None,
    }
}

fn reasoning_item(seq: u64, ts_ms: u64) -> TranscriptItem {
    TranscriptItem {
        seq,
        agent: AgentId::main(),
        ts_ms,
        kind: TranscriptKind::Reasoning {
            text: "weighing it".into(),
            complete: true,
        },
    }
}

fn answer_item(seq: u64, ts_ms: u64) -> TranscriptItem {
    TranscriptItem {
        seq,
        agent: AgentId::main(),
        ts_ms,
        kind: TranscriptKind::Assistant {
            text: "done".into(),
            complete: true,
        },
    }
}

/// Redesign §9: the reasoning block's head reads `14s` — the span until the
/// next item started — however the items arrived.
#[test]
fn a_reasoning_block_is_sealed_with_its_span_when_the_next_item_starts() {
    let mut t = Transcript::<()>::new(16);
    t.upsert(reasoning_item(1, 10_000));
    assert_eq!(t.cells[0].stats, None, "still the newest: span unknown");
    // A client notice in between is no end of the thought.
    t.push_cell(Cell {
        id: 0,
        kind: CellKind::Item(TranscriptKind::Notice {
            level: pled_harness_types::ToastLevel::Info,
            text: "copied".into(),
        }),
        version: 0,
        ts_ms: 11_000,
        stats: None,
        perm_explain: None,
    });
    assert_eq!(t.cells[0].stats, None);
    // The next daemon item walks back past the notice and ends the block.
    t.upsert(answer_item(2, 13_000));
    assert_eq!(t.cells[0].stats.unwrap().render(), "3s");
    assert_eq!(t.cells[1].stats, None, "the notice is no reasoning");

    let mut t = Transcript::<()>::new(16);
    t.upsert(reasoning_item(1, 10_000));
    let version = t.cells[0].version;
    t.upsert(answer_item(2, 24_400));
    assert_eq!(t.cells[0].stats.unwrap().render(), "14s");
    assert_ne!(t.cells[0].version, version, "the cached block re-renders");

    // A snapshot and a history page seal the same way.
    let mut t = Transcript::<()>::new(16);
    t.reset(vec![reasoning_item(3, 1_000), answer_item(4, 3_500)], true);
    assert_eq!(t.cells[0].stats.unwrap().render(), "2s");
    t.prepend(vec![reasoning_item(1, 0), answer_item(2, 61_000)], false);
    assert_eq!(t.cells[0].stats.unwrap().render(), "1m01s");
    let mut t = Transcript::<()>::new(16);
    t.reset(vec![answer_item(4, 9_000)], true);
    t.prepend(vec![reasoning_item(3, 4_000)], false);
    assert_eq!(t.cells[0].stats.unwrap().render(), "5s");
}

/// The thinking line's `↓ N tokens` is a running total, not a per-frame scan:
/// every write of answer or reasoning text adjusts it, a user message zeroes it.
#[test]
fn the_turn_token_estimate_is_a_running_total() {
    let item = |seq: u64, kind: TranscriptKind| TranscriptItem {
        seq,
        agent: AgentId::main(),
        ts_ms: seq,
        kind,
    };
    let reasoning = |text: String| TranscriptKind::Reasoning {
        text,
        complete: true,
    };
    let mut t = Transcript::<()>::new(16);
    t.upsert(item(
        1,
        TranscriptKind::Assistant {
            text: "x".repeat(4_000),
            complete: true,
        },
    ));
    assert_eq!(t.turn_output_tokens(), 1_000);
    t.upsert(item(2, TranscriptKind::User { text: "go".into() }));
    assert_eq!(t.turn_output_tokens(), 0);
    t.upsert(item(3, reasoning("r".repeat(400))));
    t.upsert(item(
        4,
        TranscriptKind::Notice {
            level: pled_harness_types::ToastLevel::Info,
            text: "n".repeat(4_000),
        },
    ));
    t.upsert(item(
        5,
        TranscriptKind::Assistant {
            text: "a".repeat(41),
            complete: true,
        },
    ));
    assert_eq!(
        t.turn_output_tokens(),
        111,
        "441 bytes, notices not counted"
    );
    // An update replaces the cell's text, it does not add to it.
    t.upsert(item(3, reasoning("r".repeat(800))));
    assert_eq!(t.turn_output_tokens(), 211);

    // Deltas count immediately.
    t.upsert(item(
        6,
        TranscriptKind::Reasoning {
            text: String::new(),
            complete: false,
        },
    ));
    t.push_delta(6, &"d".repeat(400), true);
    assert_eq!(t.turn_output_tokens(), 311);

    // A snapshot rebuilds it from the cells it carries.
    t.reset(
        vec![
            item(1, TranscriptKind::User { text: "go".into() }),
            item(2, reasoning("r".repeat(8))),
        ],
        false,
    );
    assert_eq!(t.turn_output_tokens(), 2);
}

fn perm_request(id: &str, title: &str) -> PermissionRequest {
    PermissionRequest {
        id: PermissionId::new(id),
        agent: AgentId::main(),
        agent_name: "main".into(),
        call_id: pled_harness_types::CallId::new("call_1"),
        tool: "bash".into(),
        title: title.into(),
        detail: String::new(),
        risk: Some(pled_harness_types::RiskLevel::Confirm),
        created_at_ms: 1,
        project_rule: None,
    }
}

/// The daemon emits the same request as an event AND as a transcript item
/// (and again in a snapshot's `pending_permissions`) — all three writes must
/// land on one prompt cell.
#[test]
fn a_permission_request_lands_once_no_matter_how_often_it_arrives() {
    let mut t = Transcript::<()>::new(16);
    t.upsert_permission(perm_request("perm_1", "Bash: rm -rf /tmp/x"), 1, 10);
    // The ItemAdded echo — a different seq, the same request id.
    t.upsert(TranscriptItem {
        seq: 42,
        agent: AgentId::main(),
        ts_ms: 2,
        kind: TranscriptKind::Permission(perm_request("perm_1", "Bash: rm -rf /tmp/x")),
    });
    // …and the snapshot's pending_permissions repeat.
    t.upsert_permission(perm_request("perm_1", "Bash: rm -rf /tmp/x"), 3, 99);

    let prompts: Vec<&Cell> = t
        .cells
        .iter()
        .filter(|c| matches!(c.kind, CellKind::Item(TranscriptKind::Permission(_))))
        .collect();
    assert_eq!(prompts.len(), 1, "one request must render one prompt");
    // The first write keeps the slot; the echoes refresh it in place. The slot
    // is filed under a client id: the seqs handed to `upsert_permission` come
    // from the event counter, not from the transcript.
    assert!(is_client_id(prompts[0].id));
    assert_eq!(prompts[0].ts_ms, 3);

    // A different request is a different prompt.
    t.upsert_permission(perm_request("perm_2", "Bash: ls"), 4, 12);
    assert_eq!(t.cells.len(), 2);
}

#[test]
fn set_perm_explain_marks_the_prompt_and_reports_a_miss() {
    let mut t = Transcript::<()>::new(16);
    t.upsert_permission(perm_request("perm_1", "Bash: rm -rf /tmp/x"), 1, 10);

    assert!(t.set_perm_explain(&PermissionId::new("perm_1"), &PermExplain::Requested));
    assert_eq!(t.cells[0].perm_explain, Some(PermExplain::Requested));

    // A landing answer replaces the mark rather than stacking.
    let done = PermExplain::Done {
        text: "deletes the dir".into(),
        level: Some(ExplainLevel::High),
    };
    assert!(t.set_perm_explain(&PermissionId::new("perm_1"), &done));
    assert_eq!(t.cells[0].perm_explain, Some(done));

    // An unknown id lands nowhere.
    assert!(!t.set_perm_explain(&PermissionId::new("perm_zzz"), &PermExplain::Requested));

    // Once the verdict swapped the prompt for a notice, a late answer has no
    // target — the caller falls back to a notice of its own.
    t.cells[0].kind = CellKind::Item(TranscriptKind::Notice {
        level: pled_harness_types::ToastLevel::Warn,
        text: "Denied".into(),
    });
    assert!(!t.set_perm_explain(&PermissionId::new("perm_1"), &PermExplain::Requested));
}

fn user_item(seq: u64, text: &str) -> TranscriptItem {
    TranscriptItem {
        seq,
        agent: AgentId::main(),
        ts_ms: seq,
        kind: TranscriptKind::User {
            text: text.to_string(),
        },
    }
}

fn notice(ts_ms: u64, text: &str) -> Cell {
    Cell {
        id: ts_ms,
        kind: CellKind::Item(TranscriptKind::Notice {
            level: pled_harness_types::ToastLevel::Info,
            text: text.to_string(),
        }),
        version: 0,
        ts_ms,
        stats: None,
        perm_explain: None,
    }
}

#[test]
fn two_client_rows_in_the_same_millisecond_are_two_rows() {
    let mut t = Transcript::<()>::new(16);
    t.upsert(user_item(1, "hello"));
    t.push_cell(notice(1_700_000_000_000, "first"));
    t.push_cell(notice(1_700_000_000_000, "second"));

    assert_eq!(t.cells.len(), 3, "a shared clock must not merge two rows");
    let ids: Vec<u64> = t.cells.iter().map(|cell| cell.id).collect();
    assert_eq!(ids[0], 1);
    assert!(is_client_id(ids[1]) && is_client_id(ids[2]));
    assert_ne!(ids[1], ids[2]);
}

#[test]
fn a_client_row_never_lands_on_a_transcript_item() {
    let mut t = Transcript::<()>::new(16);
    t.upsert(user_item(7, "kept"));
    // The event counter hands the client the same number the item counter uses.
    t.push_cell(notice(7, "event 7"));

    assert_eq!(t.cells.len(), 2);
    assert_eq!(t.cells[0].id, 7);
    match &t.cells[0].kind {
        CellKind::Item(TranscriptKind::User { text }) => assert_eq!(text, "kept"),
        other => panic!("the item was replaced: {other:?}"),
    }
}

#[test]
fn a_client_row_never_moves_the_eviction_floor_over_a_real_seq() {
    let mut t = Transcript::<()>::new(3);
    for seq in 10..=12 {
        t.upsert(user_item(seq, &seq.to_string()));
    }
    // A notice whose id is a wall clock: eviction must not read it as a seq.
    t.push_cell(notice(1_700_000_000_000, "paged"));
    t.prepend(
        (7..=9)
            .map(|seq| user_item(seq, &seq.to_string()))
            .collect(),
        false,
    );

    t.upsert(user_item(13, "late"));
    t.upsert(notice_item(14, "late notice"));

    let ids: Vec<u64> = t.cells.iter().map(|cell| cell.id).collect();
    assert!(
        ids.contains(&13) && ids.contains(&14),
        "a client row must not push the floor past a real seq: {ids:?}"
    );
}

fn notice_item(seq: u64, text: &str) -> TranscriptItem {
    TranscriptItem {
        seq,
        agent: AgentId::main(),
        ts_ms: seq,
        kind: TranscriptKind::Notice {
            level: pled_harness_types::ToastLevel::Info,
            text: text.to_string(),
        },
    }
}

#[test]
fn a_history_cursor_never_points_at_a_client_row() {
    let mut t = Transcript::<()>::new(16);
    t.upsert(user_item(4, "oldest daemon row"));
    t.push_cell(notice(1_700_000_000_000, "notice"));
    assert_eq!(
        t.oldest_seq(),
        Some(4),
        "GetHistory must be asked for the oldest item seq, not a clock"
    );
}

#[test]
fn the_byte_cap_drops_the_oldest_rows_but_keeps_the_stream_and_the_prompt() {
    let mut t = Transcript::<()>::new(64);
    t.set_max_bytes(4_000);
    t.upsert(TranscriptItem {
        seq: 1,
        agent: AgentId::main(),
        ts_ms: 1,
        kind: TranscriptKind::Assistant {
            text: "x".repeat(1_000),
            complete: false,
        },
    });
    t.upsert_permission(perm_request("perm_1", "Bash: ls"), 2, 1_700_000_000_000);
    for seq in 2..8 {
        t.upsert(TranscriptItem {
            seq,
            agent: AgentId::main(),
            ts_ms: seq,
            kind: TranscriptKind::ToolCall {
                call_id: pled_harness_types::CallId::new(format!("call_{seq}")),
                name: "bash".into(),
                title: "bash".into(),
                intent: None,
                status: pled_harness_types::ToolStatus::Ok,
                preview: "y".repeat(1_000),
                diff: None,
                duration_ms: None,
                task: None,
            },
        });
    }

    assert!(t.bytes() > 4_000 || t.cells.len() < 8, "the cap must bite");
    assert_eq!(t.live_cell, Some(1), "the streaming row is pinned");
    assert!(
        t.cells
            .iter()
            .any(|cell| matches!(&cell.kind, CellKind::Item(TranscriptKind::Permission(_)))),
        "a prompt waiting for a verdict is pinned"
    );
    assert_eq!(
        t.oldest_seq(),
        Some(1),
        "the oldest row is the one that goes"
    );
}

#[test]
fn an_update_after_an_eviction_replaces_the_row_instead_of_copying_it() {
    let mut t = Transcript::<()>::new(2);
    t.upsert(user_item(1, "one"));
    t.upsert(user_item(2, "two"));
    t.upsert(user_item(3, "three"));
    assert_eq!(
        t.cells.iter().map(|cell| cell.id).collect::<Vec<_>>(),
        vec![2, 3]
    );

    t.upsert(user_item(2, "two again"));
    t.upsert(user_item(3, "three again"));
    assert_eq!(
        t.cells.iter().map(|cell| cell.id).collect::<Vec<_>>(),
        vec![2, 3],
        "an eviction that left the length unchanged must not stale the lookup"
    );
    assert_eq!(t.cells.len(), 2);
}

#[test]
fn a_repeated_permission_in_a_history_page_does_not_prompt_twice() {
    let mut t = Transcript::<()>::new(16);
    t.upsert_permission(perm_request("perm_1", "Bash: ls"), 1, 1_700_000_000_000);
    t.prepend(
        vec![TranscriptItem {
            seq: 3,
            agent: AgentId::main(),
            ts_ms: 3,
            kind: TranscriptKind::Permission(perm_request("perm_1", "Bash: ls")),
        }],
        false,
    );

    let prompts = t
        .cells
        .iter()
        .filter(|cell| matches!(cell.kind, CellKind::Item(TranscriptKind::Permission(_))))
        .count();
    assert_eq!(prompts, 1);
}

/// The same tool item once its call is over: the daemon's preview is the body.
fn finished_tool_item(seq: u64, preview: &str) -> TranscriptItem {
    let mut item = tool_item(seq, &AgentId::main());
    if let TranscriptKind::ToolCall {
        status,
        preview: body,
        ..
    } = &mut item.kind
    {
        *status = pled_harness_types::ToolStatus::Ok;
        *body = preview.to_string();
    }
    item
}

/// A live body belongs to the cell that is running. When the call finishes
/// the daemon's preview is the body, and a chunk that lands afterwards must
/// not resurrect the old one.
#[test]
fn a_tool_output_chunk_after_the_call_finished_is_dropped() {
    let mut t = Transcript::<()>::new(8);
    t.upsert(tool_item(1, &AgentId::main()));
    t.push_tool_output(1, "Compiling\n");
    assert_eq!(t.tool_streams.get(1).map(|s| s.text), Some("Compiling\n"));

    t.upsert(finished_tool_item(1, "Compiled"));
    assert_eq!(t.tool_streams.get(1), None);

    t.push_tool_output(1, "late chunk\n");
    assert_eq!(
        t.tool_streams.get(1),
        None,
        "a finished cell keeps no live body"
    );
}

/// An evicted cell's live body goes with it: the buffer is capped, but a
/// session that runs and scrolls thousands of calls must not sit on the
/// bodies of calls that left the screen.
#[test]
fn evicting_a_running_tool_cell_frees_its_live_body() {
    let mut t = Transcript::<()>::new(1);
    t.upsert(tool_item(1, &AgentId::main()));
    t.push_tool_output(1, "one\n");
    t.upsert(tool_item(2, &AgentId::main()));
    t.push_tool_output(2, "two\n");

    assert_eq!(
        t.tool_streams.get(1),
        None,
        "the evicted call's body is gone"
    );
    assert_eq!(t.tool_streams.get(2).map(|s| s.text), Some("two\n"));
}

/// A delta for a cell that is not on screen at all (evicted, or a different
/// agent's transcript) is refused rather than buffered.
#[test]
fn a_tool_output_chunk_for_an_unknown_cell_is_refused() {
    let mut t = Transcript::<()>::new(8);
    t.push_tool_output(99, "orphan\n");
    assert_eq!(t.tool_streams.get(99), None);
}

#[test]
fn turn_duration_survives_agent_idle_before_turn_ended() {
    use crate::state::ClientState;
    use pled_harness_types::stream::Usage;
    use pled_harness_types::{
        AgentInfo, AgentKind, AgentStatus, Config, Effort, Event, ModelRoute, TurnStop,
    };

    let mut state: ClientState = ClientState::new(Config::default(), "0.1.0".into());
    let now = Instant::now();
    let turn = pled_harness_types::TurnId::new("trn_idle_race");

    state.apply_event(
        1,
        Event::TurnStarted {
            agent: AgentId::main(),
            turn: turn.clone(),
        },
        now,
    );
    state.apply_event(
        2,
        Event::ItemAdded(TranscriptItem {
            seq: 2,
            agent: AgentId::main(),
            ts_ms: pled_harness_types::time::now_ms(),
            kind: TranscriptKind::Assistant {
                text: "Done".into(),
                complete: true,
            },
        }),
        now + Duration::from_secs(4),
    );
    // Main agent transitions to Idle right before `TurnEnded` lands.
    let idle_info = AgentInfo {
        id: AgentId::main(),
        name: "main".into(),
        kind: AgentKind::Main,
        status: AgentStatus::Idle,
        activity: None,
        started_at_ms: 0,
        finished_at_ms: None,
        tokens_in: 0,
        tokens_out: 0,
        model: ModelRoute::new("anthropic", "opus-5.5"),
        effort: Effort::High,
        parent: None,
        summary: None,
        error: None,
    };
    state.apply_event(
        3,
        Event::AgentUpdated(idle_info),
        now + Duration::from_secs(4),
    );
    state.apply_event(
        4,
        Event::TurnEnded {
            agent: AgentId::main(),
            turn,
            usage: Some(Usage {
                input_tokens: 200,
                output_tokens: 50,
                reasoning_tokens: 0,
                cache_read_tokens: 0,
                cache_write_tokens: 0,
            }),
            stop: TurnStop::Completed,
        },
        now + Duration::from_millis(4_100),
    );

    let stats = state.transcript.cells[0]
        .stats
        .expect("turn stats should be attached")
        .render();
    assert!(stats.contains("4.1s"), "expected 4.1s, got {stats}");
}

#[test]
fn stopped_turn_leaves_stopped_mark_with_or_without_assistant_cell() {
    use crate::state::ClientState;
    use pled_harness_types::{Config, Event, TurnStop};

    let mut state: ClientState = ClientState::new(Config::default(), "0.1.0".into());
    let now = Instant::now();
    let t1 = pled_harness_types::TurnId::new("trn_stop_1");
    state.apply_event(
        1,
        Event::TurnStarted {
            agent: AgentId::main(),
            turn: t1.clone(),
        },
        now,
    );
    state.apply_event(
        2,
        Event::TurnEnded {
            agent: AgentId::main(),
            turn: t1,
            usage: None,
            stop: TurnStop::Interrupted,
        },
        now + Duration::from_secs(2),
    );
    assert!(state.transcript.cells.iter().any(|c| matches!(
        &c.kind,
        CellKind::Item(TranscriptKind::Notice { text, .. }) if text.contains("Stopped")
    )));

    let t2 = pled_harness_types::TurnId::new("trn_stop_2");
    state.apply_event(
        3,
        Event::TurnStarted {
            agent: AgentId::main(),
            turn: t2.clone(),
        },
        now + Duration::from_secs(3),
    );
    state.apply_event(
        4,
        Event::ItemAdded(TranscriptItem {
            seq: 4,
            agent: AgentId::main(),
            ts_ms: 4_000,
            kind: TranscriptKind::User { text: "try".into() },
        }),
        now + Duration::from_secs(3),
    );
    state.apply_event(
        5,
        Event::ItemAdded(TranscriptItem {
            seq: 5,
            agent: AgentId::main(),
            ts_ms: 5_000,
            kind: TranscriptKind::Assistant {
                text: "partial".into(),
                complete: true,
            },
        }),
        now + Duration::from_secs(4),
    );
    state.apply_event(
        6,
        Event::TurnEnded {
            agent: AgentId::main(),
            turn: t2,
            usage: None,
            stop: TurnStop::Interrupted,
        },
        now + Duration::from_secs(5),
    );
    let asst = state
        .transcript
        .cells
        .iter()
        .find(|c| matches!(&c.kind, CellKind::Item(TranscriptKind::Assistant { .. })))
        .expect("assistant cell");
    assert!(
        asst.stats
            .is_some_and(|s| s.render().starts_with("Stopped")),
        "expected Stopped mark, got {:?}",
        asst.stats
    );
}

/// A thought right after the user's message counts from when it was sent:
/// providers that deliver reasoning in one burst at the end must not read 0s.
#[test]
fn a_turn_opening_thought_counts_from_the_user_message() {
    let mut t = Transcript::<()>::new(16);
    t.upsert(TranscriptItem {
        seq: 1,
        agent: AgentId::main(),
        ts_ms: 1_000,
        kind: TranscriptKind::User {
            text: "think".into(),
        },
    });
    t.upsert(reasoning_item(2, 9_000));
    t.upsert(answer_item(3, 9_100));
    assert_eq!(t.cells[1].stats.unwrap().render(), "8s");
}

#[test]
fn a_sub_second_thought_reads_under_one_second() {
    let mut t = Transcript::<()>::new(16);
    t.upsert(reasoning_item(1, 10_000));
    t.upsert(answer_item(2, 10_400));
    assert_eq!(t.cells[0].stats.unwrap().render(), "<1s");
}
