//! Unit tests for internal Claude Code transport building blocks.

use std::io::Cursor;
use std::path::PathBuf;

use pled_harness_types::{Effort, StopReason, StreamEvent, Usage};
use serde_json::{Value, json};
use tokio::io::BufReader;

use super::ClaudeConfig;
use super::control::{self, ControlResponse};
use super::events::{DecodedLine, EventDecoder};
use super::framing::{
    BoundedLineReader, LineRead, MAX_STDERR_TAIL_BYTES, StderrTail, is_oversized_result_line,
};
use super::launch::{SessionFiles, build_command, format_allowed_tools, format_system_prompt};
use super::models::static_models;
use super::status::parse_version;
use super::wire::{encode_user_message, strip_mcp_prefix};
use crate::{
    ImageInput, McpServerSpec, RateWindow, SessionSpec, SystemPrompt, TransportError,
    TransportEvent, UserInput,
};

#[test]
fn static_models_catalog_matches_verified_cli_specs() {
    let models = static_models();
    let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(
        ids,
        vec![
            "claude-opus-5-5",
            "claude-sonnet-5-5",
            "claude-haiku-5-5",
            "claude-fable-5-2",
        ]
    );
    let expected_efforts = vec![
        Effort::Low,
        Effort::Medium,
        Effort::High,
        Effort::XHigh,
        Effort::Max,
    ];
    for model in &models {
        assert_eq!(model.efforts, expected_efforts);
        assert_eq!(model.context_window, Some(1_000_000));
        assert!(model.default_effort.is_some());
    }
}

#[test]
fn version_parser_extracts_semver_token() {
    assert_eq!(
        parse_version("2.1.326 (Claude Code)\n"),
        Some("2.1.326".to_string())
    );
    assert_eq!(parse_version("  2.1.326\n"), Some("2.1.326".to_string()));
    assert_eq!(parse_version("   \n\t "), None);
}

#[test]
fn system_prompt_and_allowed_tools_formatting() {
    assert_eq!(
        format_system_prompt("stable", "dynamic"),
        "stable\n\ndynamic"
    );
    assert_eq!(format_system_prompt("stable", ""), "stable");
    assert_eq!(format_system_prompt("", "dynamic"), "dynamic");
    assert_eq!(format_system_prompt("", ""), "");

    assert_eq!(format_allowed_tools(&[], false), None);
    assert_eq!(
        format_allowed_tools(&["read".to_string(), "mcp__p__edit".to_string()], false),
        Some("mcp__p__read,mcp__p__edit".to_string())
    );
    assert_eq!(
        format_allowed_tools(&["read".to_string()], true),
        Some("mcp__p__read,WebSearch".to_string())
    );
    assert_eq!(
        format_allowed_tools(&[], true),
        Some("WebSearch".to_string())
    );
    assert_eq!(strip_mcp_prefix("mcp__p__echo_x"), "echo_x");
    assert_eq!(strip_mcp_prefix("plain_tool"), "plain_tool");
}

#[test]
fn control_protocol_requests_and_responses() {
    let (req_id, line) = control::build_interrupt_request();
    // UUIDv4 shape: 8-4-4-4-12 with version 4 nibble.
    let parts: Vec<&str> = req_id.split('-').collect();
    assert_eq!(parts.len(), 5);
    assert_eq!(parts[0].len(), 8);
    assert_eq!(parts[1].len(), 4);
    assert!(parts[2].starts_with('4'));
    assert_eq!(parts[4].len(), 12);

    let parsed: Value = serde_json::from_str(&line).expect("valid interrupt JSON");
    assert_eq!(parsed["type"], "control_request");
    assert_eq!(parsed["request_id"], req_id);
    assert_eq!(parsed["request"]["subtype"], "interrupt");

    let (m_id, m_line) =
        control::build_set_model_request("claude-opus-5-5").expect("set_model JSON");
    let parsed_m: Value = serde_json::from_str(&m_line).expect("valid set_model JSON");
    assert_eq!(parsed_m["type"], "control_request");
    assert_eq!(parsed_m["request_id"], m_id);
    assert_eq!(parsed_m["request"]["subtype"], "set_model");
    assert_eq!(parsed_m["request"]["model"], "claude-opus-5-5");

    let ok_resp = json!({
        "type": "control_response",
        "response": {"subtype": "success", "request_id": m_id}
    });
    assert_eq!(
        control::parse_control_response(&ok_resp),
        Some(ControlResponse::Success {
            request_id: m_id.clone()
        })
    );

    let err_resp = json!({
        "type": "control_response",
        "response": {"subtype": "error", "request_id": m_id, "error": "nope"}
    });
    assert_eq!(
        control::parse_control_response(&err_resp),
        Some(ControlResponse::Error {
            request_id: m_id,
            message: "nope".to_string()
        })
    );
}

#[test]
fn user_input_encoding_handles_text_images_and_seed() {
    let input = UserInput {
        text: "describe this".to_string(),
        images: vec![ImageInput {
            media_type: "image/png".to_string(),
            data_base64: "AAAA".to_string(),
        }],
    };
    let line = encode_user_message(&input, Some("prior work summary")).expect("encode");
    let v: Value = serde_json::from_str(&line).expect("json");
    assert_eq!(v["type"], "user");
    assert_eq!(v["message"]["role"], "user");
    let content = v["message"]["content"].as_array().expect("content array");
    assert_eq!(content.len(), 3);
    assert_eq!(content[0]["type"], "text");
    assert!(
        content[0]["text"]
            .as_str()
            .expect("seed text")
            .contains("Summary of the conversation so far:\n\nprior work summary")
    );
    assert_eq!(content[1]["type"], "text");
    assert_eq!(content[1]["text"], "describe this");
    assert_eq!(content[2]["type"], "image");
    assert_eq!(content[2]["source"]["type"], "base64");
    assert_eq!(content[2]["source"]["media_type"], "image/png");
    assert_eq!(content[2]["source"]["data"], "AAAA");
}

#[test]
fn stderr_tail_caps_at_2kb_and_strips_split_utf8() {
    let mut tail = StderrTail::new(MAX_STDERR_TAIL_BYTES);
    let prefix = "A".repeat(4000);
    tail.push(prefix.as_bytes());
    tail.push("END_MARKER".as_bytes());
    let s = tail.to_string_lossy();
    assert!(s.len() <= MAX_STDERR_TAIL_BYTES);
    assert!(s.ends_with("END_MARKER"));

    // Multi-byte UTF-8 boundary: push a 4-byte emoji then enough ASCII to slice through it.
    let mut small = StderrTail::new(5);
    small.push("🚀abcd".as_bytes()); // 4 + 4 = 8 bytes -> keeps last 5 bytes = [last byte of 🚀, a, b, c, d]
    assert_eq!(small.to_string_lossy(), "abcd");
}

#[tokio::test]
async fn bounded_line_reader_drops_oversized_and_recovers() {
    let data = b"ok-1\n01234567890123456789\nok-2\r\n";
    let mut reader =
        BoundedLineReader::new(BufReader::with_capacity(8, Cursor::new(&data[..])), 10);

    assert_eq!(
        reader.next_line().await.expect("line 1"),
        LineRead::Line(b"ok-1".to_vec())
    );
    assert_eq!(
        reader.next_line().await.expect("oversized"),
        LineRead::Oversized {
            discarded_bytes: 20,
            prefix: b"0123456789".to_vec(),
        }
    );
    assert_eq!(
        reader.next_line().await.expect("line 2"),
        LineRead::Line(b"ok-2".to_vec())
    );
    assert_eq!(reader.next_line().await.expect("eof"), LineRead::Eof);
}

#[test]
fn event_decoder_dedups_session_id_and_sums_usage() {
    let mut dec = EventDecoder::new(None);

    let init = br#"{"type":"system","subtype":"init","session_id":"s1"}"#;
    match dec.decode_line(init).expect("init 1") {
        DecodedLine::Continue { events, session_id } => {
            assert_eq!(session_id.as_deref(), Some("s1"));
            assert_eq!(events, vec![TransportEvent::ExternalSessionId("s1".into())]);
        }
        other => panic!("unexpected {other:?}"),
    }

    // Second init with the same id must not emit ExternalSessionId again.
    match dec.decode_line(init).expect("init 2") {
        DecodedLine::Continue { events, .. } => assert!(events.is_empty()),
        other => panic!("unexpected {other:?}"),
    }

    // Rate limit windows are sorted deterministically.
    let rl = br#"{"type":"rate_limit_event","rate_limit_info":{"unifiedWindows":{"seven_day":{"utilization":0.2,"resetsAt":200},"five_hour":{"utilization":0.1,"resetsAt":100}}}}"#;
    match dec.decode_line(rl).expect("rate limit") {
        DecodedLine::Continue { events, .. } => {
            assert_eq!(
                events,
                vec![TransportEvent::RateLimit(vec![
                    RateWindow {
                        id: "five_hour".into(),
                        utilization: 0.1,
                        resets_at: Some(100),
                    },
                    RateWindow {
                        id: "seven_day".into(),
                        utilization: 0.2,
                        resets_at: Some(200),
                    },
                ])]
            );
        }
        other => panic!("unexpected {other:?}"),
    }

    // Assistant snapshot is ignored (partial messages handle streaming).
    let assistant = br#"{"type":"assistant","message":{"content":[{"type":"text","text":"dup"}]}}"#;
    match dec.decode_line(assistant).expect("assistant") {
        DecodedLine::Continue { events, .. } => assert!(events.is_empty()),
        other => panic!("unexpected {other:?}"),
    }

    // Result sums input_tokens = raw + cache_read + cache_write.
    let result = br#"{"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn","session_id":"s1","usage":{"input_tokens":5,"cache_read_input_tokens":100,"cache_creation_input_tokens":20,"output_tokens":30,"output_tokens_details":{"thinking_tokens":12}}}"#;
    match dec.decode_line(result).expect("result") {
        DecodedLine::TurnFinished { events, .. } => {
            assert_eq!(
                events,
                vec![TransportEvent::TurnEnd {
                    stop: StopReason::EndTurn,
                    usage: Usage {
                        input_tokens: 125,
                        output_tokens: 30,
                        reasoning_tokens: 12,
                        cache_read_tokens: 100,
                        cache_write_tokens: 20,
                    },
                }]
            );
        }
        other => panic!("unexpected {other:?}"),
    }

    // Error result maps to TransportError::Remote.
    let err_res =
        br#"{"type":"result","subtype":"error_max_turns","is_error":true,"errors":["limit hit"],"usage":{"input_tokens":123}}"#;
    match dec.decode_line(err_res).expect("err_res") {
        DecodedLine::TurnError {
            error: TransportError::Remote(msg),
            events,
            ..
        } => {
            assert_eq!(msg, "limit hit");
            assert_eq!(
                events,
                vec![TransportEvent::TurnUsage(Usage {
                    input_tokens: 123,
                    ..Usage::default()
                })]
            );
        }
        other => panic!("unexpected {other:?}"),
    }

    // Stream event error maps directly to TransportError::Remote.
    let stream_err =
        br#"{"type":"stream_event","event":{"type":"error","error":{"message":"overloaded"}}}"#;
    assert!(matches!(
        dec.decode_line(stream_err),
        Err(TransportError::Remote(msg)) if msg == "overloaded"
    ));

    // MessageStart + MessageStop without message_delta synthesizes MessageEnd.
    let m_start = br#"{"type":"stream_event","event":{"type":"message_start","message":{"model":"claude-opus-5-5"}}}"#;
    match dec.decode_line(m_start).expect("m_start") {
        DecodedLine::Continue { events, .. } => {
            assert_eq!(
                events,
                vec![TransportEvent::Stream(StreamEvent::MessageStart {
                    model: Some("claude-opus-5-5".into()),
                })]
            );
        }
        other => panic!("unexpected {other:?}"),
    }
    let m_stop = br#"{"type":"stream_event","event":{"type":"message_stop"}}"#;
    match dec.decode_line(m_stop).expect("m_stop") {
        DecodedLine::Continue { events, .. } => {
            assert_eq!(
                events,
                vec![TransportEvent::Stream(StreamEvent::MessageEnd {
                    stop: StopReason::EndTurn,
                })]
            );
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn event_decoder_emits_per_request_usage_from_message_start_and_delta() {
    let mut dec = EventDecoder::new(None);

    // Case 1: Anthropic SSE split — input/cache in message_start, output in message_delta.
    let start1 = br#"{"type":"stream_event","event":{"type":"message_start","message":{"model":"claude-haiku-5-5","usage":{"input_tokens":2,"cache_creation_input_tokens":1084,"cache_read_input_tokens":0,"output_tokens":4}}},"parent_tool_use_id":null}"#;
    match dec.decode_line(start1).expect("start1") {
        DecodedLine::Continue { events, .. } => {
            assert_eq!(
                events,
                vec![
                    TransportEvent::Stream(StreamEvent::MessageStart {
                        model: Some("claude-haiku-5-5".into()),
                    }),
                    TransportEvent::Stream(StreamEvent::Usage(Usage {
                        input_tokens: 1086,
                        output_tokens: 4,
                        cache_write_tokens: 1084,
                        ..Usage::default()
                    }))
                ]
            );
        }
        other => panic!("unexpected {other:?}"),
    }

    // A nonterminal delta must neither lose the start's input nor freeze the final output.
    let partial =
        br#"{"type":"stream_event","event":{"type":"message_delta","usage":{"output_tokens":10}}}"#;
    let DecodedLine::Continue { events, .. } = dec.decode_line(partial).unwrap() else {
        panic!()
    };
    assert_eq!(
        events,
        vec![TransportEvent::Stream(StreamEvent::Usage(Usage {
            input_tokens: 1086,
            cache_write_tokens: 1084,
            output_tokens: 10,
            ..Usage::default()
        }))]
    );
    let delta1 = br#"{"type":"stream_event","event":{"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":24}},"parent_tool_use_id":null}"#;
    match dec.decode_line(delta1).expect("delta1") {
        DecodedLine::Continue { events, .. } => {
            assert_eq!(
                events,
                vec![
                    TransportEvent::Stream(StreamEvent::Usage(Usage {
                        input_tokens: 1086,
                        output_tokens: 24,
                        reasoning_tokens: 0,
                        cache_read_tokens: 0,
                        cache_write_tokens: 1084,
                    })),
                    TransportEvent::Stream(StreamEvent::MessageEnd {
                        stop: StopReason::ToolUse,
                    }),
                ]
            );
        }
        other => panic!("unexpected {other:?}"),
    }

    // message_stop after message_delta must NOT emit Usage a second time.
    let stop1 =
        br#"{"type":"stream_event","event":{"type":"message_stop"},"parent_tool_use_id":null}"#;
    match dec.decode_line(stop1).expect("stop1") {
        DecodedLine::Continue { events, .. } => assert!(events.is_empty()),
        other => panic!("unexpected {other:?}"),
    }

    // Case 2: Claude Code 2.1.326 eventsB.jsonl shape — both message_start and message_delta
    // carry full usage + thinking_tokens, followed by eventsC-like summed result.
    let start2 = br#"{"type":"stream_event","event":{"type":"message_start","message":{"model":"claude-haiku-5-5","usage":{"input_tokens":2,"cache_creation_input_tokens":88,"cache_read_input_tokens":1084,"output_tokens":8}}},"parent_tool_use_id":null}"#;
    let _ = dec.decode_line(start2).expect("start2");

    let delta2 = br#"{"type":"stream_event","event":{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"input_tokens":2,"cache_creation_input_tokens":88,"cache_read_input_tokens":1084,"output_tokens":49,"output_tokens_details":{"thinking_tokens":15}}},"parent_tool_use_id":null}"#;
    match dec.decode_line(delta2).expect("delta2") {
        DecodedLine::Continue { events, .. } => {
            assert_eq!(
                events,
                vec![
                    TransportEvent::Stream(StreamEvent::Usage(Usage {
                        // Real context size for request 2: 2 + 1084 + 88 = 1174
                        input_tokens: 1174,
                        output_tokens: 49,
                        reasoning_tokens: 15,
                        cache_read_tokens: 1084,
                        cache_write_tokens: 88,
                    })),
                    TransportEvent::Stream(StreamEvent::MessageEnd {
                        stop: StopReason::EndTurn,
                    }),
                ]
            );
        }
        other => panic!("unexpected {other:?}"),
    }

    // Whole-turn result (eventsC.jsonl line 6 shape) stays the sum across requests for cost.
    let result = br#"{"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn","session_id":"s1","usage":{"input_tokens":4,"cache_creation_input_tokens":1172,"cache_read_input_tokens":1084,"output_tokens":73,"output_tokens_details":{"thinking_tokens":15}}}"#;
    match dec.decode_line(result).expect("result") {
        DecodedLine::TurnFinished { events, .. } => {
            assert_eq!(
                events,
                vec![
                    TransportEvent::ExternalSessionId("s1".into()),
                    TransportEvent::TurnEnd {
                        stop: StopReason::EndTurn,
                        usage: Usage {
                            input_tokens: 2260,
                            output_tokens: 73,
                            reasoning_tokens: 15,
                            cache_read_tokens: 1084,
                            cache_write_tokens: 1172,
                        },
                    },
                ]
            );
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn oversized_result_prefix_detection_handles_both_key_orders() {
    assert!(is_oversized_result_line(
        br#"{"type":"result","subtype":"success","result":"aaaa"#
    ));
    assert!(is_oversized_result_line(
        br#"{"type": "result", "is_error": false, "result": "aaaa"#
    ));
    // Real Claude Code 2.1.326 field ordering (eventsB.jsonl line 36):
    // duration_api_ms + total_cost_usd precede `"result":"<huge>"` and `"type":"result"`.
    assert!(is_oversized_result_line(
        br#"{"t":2.92,"duration_api_ms":2477,"stop_reason":"end_turn","session_id":"s1","total_cost_usd":0.00014,"result":"aaaa"#
    ));

    // Non-result oversized lines must NOT be misclassified even if payload mentions result keys.
    assert!(!is_oversized_result_line(
        br#"{"type":"system","subtype":"huge","pad":"\"type\":\"result\" total_cost_usd"#
    ));
    assert!(!is_oversized_result_line(
        br#"{"type":"user","message":{"content":[{"type":"tool_result","text":"{\"type\":\"result\",\"total_cost_usd\":1}"}]}}"#
    ));
    assert!(!is_oversized_result_line(
        br#"{"type":"assistant","message":{"content":[{"type":"text","text":"duration_api_ms"}]}}"#
    ));
    assert!(!is_oversized_result_line(
        br#"{"type":"stream_event","event":{"type":"content_block_delta"}}"#
    ));
}

#[test]
fn empty_mcp_command_omits_mcp_server_entry_and_allowed_tools() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let spec = SessionSpec {
        cwd: tmp.path().to_path_buf(),
        model: "claude-haiku-5-5".to_string(),
        effort: None,
        system: SystemPrompt {
            stable: "Compaction prompt".to_string(),
            dynamic: String::new(),
        },
        mcp: McpServerSpec {
            command: PathBuf::new(),
            args: Vec::new(),
            tools: vec!["should_be_ignored".to_string()],
            http: None,
        },
        native_web_search: false,
        resume: None,
        fork_from: None,
        seed: None,
    };

    let files = SessionFiles::create(tmp.path(), &spec).expect("create files");
    let mcp_doc: Value = serde_json::from_str(
        &std::fs::read_to_string(&files.mcp_config_path).expect("read mcp config"),
    )
    .expect("valid json");
    assert_eq!(mcp_doc, json!({ "mcpServers": {} }));

    let cfg = ClaudeConfig {
        command: PathBuf::from("claude"),
        max_live: 2,
        runtime_dir: tmp.path().to_path_buf(),
        extra_env: Vec::new(),
    };
    let cmd = build_command(&cfg, &spec, &files, None);
    let args: Vec<String> = cmd
        .as_std()
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert!(args.contains(&"--strict-mcp-config".to_string()));
    assert!(!args.contains(&"--allowedTools".to_string()));
    files.cleanup();
}

#[test]
fn native_web_search_flags_and_event_decoding() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let spec_with_mcp = SessionSpec {
        cwd: tmp.path().to_path_buf(),
        model: "claude-haiku-5-5".to_string(),
        effort: None,
        system: SystemPrompt::default(),
        mcp: McpServerSpec {
            command: PathBuf::from("/usr/bin/pled"),
            args: vec!["mcp-bridge".to_string()],
            tools: vec!["read".to_string()],
            http: None,
        },
        native_web_search: true,
        resume: None,
        fork_from: None,
        seed: None,
    };
    let files = SessionFiles::create(tmp.path(), &spec_with_mcp).expect("create files");
    let cfg = ClaudeConfig {
        command: PathBuf::from("claude"),
        max_live: 2,
        runtime_dir: tmp.path().to_path_buf(),
        extra_env: Vec::new(),
    };
    let args: Vec<String> = build_command(&cfg, &spec_with_mcp, &files, None)
        .as_std()
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let tools_pos = args.iter().position(|a| a == "--tools").expect("--tools");
    assert_eq!(args[tools_pos + 1], "WebSearch");
    let allowed_pos = args
        .iter()
        .position(|a| a == "--allowedTools")
        .expect("--allowedTools");
    assert_eq!(args[allowed_pos + 1], "mcp__p__read,WebSearch");
    files.cleanup();

    let mut spec_no_mcp = spec_with_mcp;
    spec_no_mcp.mcp.command = PathBuf::new();
    let files2 = SessionFiles::create(tmp.path(), &spec_no_mcp).expect("create files");
    let args2: Vec<String> = build_command(&cfg, &spec_no_mcp, &files2, None)
        .as_std()
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let allowed_pos2 = args2
        .iter()
        .position(|a| a == "--allowedTools")
        .expect("--allowedTools");
    assert_eq!(args2[allowed_pos2 + 1], "WebSearch");
    files2.cleanup();

    // Native WebSearch tool_use + user tool_result emits NativeToolResult; MCP tool does not.
    let mut dec = EventDecoder::new(None);
    let _ = dec
        .decode_line(br#"{"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"tu_native","name":"WebSearch"}}}"#)
        .expect("native start");
    let _ = dec
        .decode_line(br#"{"type":"stream_event","event":{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"tu_mcp","name":"mcp__p__read"}}}"#)
        .expect("mcp start");
    match dec
        .decode_line(br#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"tu_mcp","content":"file body"},{"type":"tool_result","tool_use_id":"tu_native","content":"search hits","is_error":false}]}}"#)
        .expect("user line")
    {
        DecodedLine::Continue { events, .. } => {
            assert_eq!(
                events,
                vec![TransportEvent::NativeToolResult {
                    call_id: pled_harness_types::CallId::new("tu_native"),
                    output: "search hits".to_string(),
                    is_error: false,
                }]
            );
        }
        other => panic!("unexpected {other:?}"),
    }

    // server_tool_use + web_search_tool_result (results array and error object).
    let srv_start = dec
        .decode_line(br#"{"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"server_tool_use","id":"srv_1","name":"web_search"}}}"#)
        .expect("srv start");
    assert!(matches!(
        srv_start,
        DecodedLine::Continue { events, .. }
            if events == vec![TransportEvent::Stream(StreamEvent::ToolCallStart {
                index: 0,
                id: pled_harness_types::CallId::new("srv_1"),
                name: "web_search".to_string(),
            })]
    ));
    let srv_res = dec
        .decode_line(br#"{"type":"stream_event","event":{"type":"content_block_start","index":1,"content_block":{"type":"web_search_tool_result","tool_use_id":"srv_1","content":[{"type":"web_search_result","title":"Rust","url":"https://rust-lang.org"}]}}}"#)
        .expect("srv res");
    assert!(matches!(
        srv_res,
        DecodedLine::Continue { events, .. }
            if events == vec![TransportEvent::NativeToolResult {
                call_id: pled_harness_types::CallId::new("srv_1"),
                output: "- [Rust](https://rust-lang.org)".to_string(),
                is_error: false,
            }]
    ));
    let _ = dec
        .decode_line(br#"{"type":"stream_event","event":{"type":"content_block_start","index":2,"content_block":{"type":"server_tool_use","id":"srv_err","name":"web_search"}}}"#)
        .expect("srv err start");
    let srv_err = dec
        .decode_line(br#"{"type":"stream_event","event":{"type":"content_block_start","index":3,"content_block":{"type":"web_search_tool_result","tool_use_id":"srv_err","content":{"type":"web_search_tool_result_error","error_code":"too_many_requests"}}}}"#)
        .expect("srv err");
    assert!(matches!(
        srv_err,
        DecodedLine::Continue { events, .. }
            if events == vec![TransportEvent::NativeToolResult {
                call_id: pled_harness_types::CallId::new("srv_err"),
                output: "web search error: too_many_requests".to_string(),
                is_error: true,
            }]
    ));
}

/// Needs a POSIX fake CLI (`fake_claude.py` is a shebang script); Windows covers the same
/// teardown against `.cmd` shims in `tests/windows.rs`.
#[cfg(unix)]
mod hung_cli {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    use futures::StreamExt;
    use pled_harness_types::StreamEvent;
    use serde_json::Value;

    use crate::claude::ClaudeConfig;
    use crate::claude::pool::ProcessPool;
    use crate::claude::session::ClaudeSession;
    use crate::{
        McpServerSpec, SessionSpec, SystemPrompt, TransportEvent, TransportSession, UserInput,
    };

    #[tokio::test]
    async fn interrupt_drain_timeout_kills_hung_cli_and_recovers_on_next_send() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let launch_log = tmp.path().join("launch.jsonl");
        let fake_cli =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude/fake_claude.py");

        let pool = Arc::new(ProcessPool::new(
            ClaudeConfig {
                command: fake_cli,
                max_live: 2,
                runtime_dir: tmp.path().join("rt"),
                extra_env: vec![
                    ("FAKE_CLAUDE_SCENARIO".into(), "hang_interrupt".into()),
                    (
                        "FAKE_CLAUDE_LAUNCH_LOG".into(),
                        launch_log.display().to_string(),
                    ),
                ],
            },
            None,
        ));

        let spec = SessionSpec {
            cwd: tmp.path().to_path_buf(),
            model: "claude-haiku-5-5".to_string(),
            effort: None,
            system: SystemPrompt::default(),
            mcp: McpServerSpec {
                command: PathBuf::new(),
                args: Vec::new(),
                tools: Vec::new(),
                http: None,
            },
            native_web_search: false,
            resume: None,
            fork_from: None,
            seed: None,
        };
        let key = pool.register(spec);
        let session = ClaudeSession::new(Arc::clone(&pool), key)
            .with_interrupt_drain_timeout(Duration::from_millis(150));

        let mut stream = session
            .send(UserInput {
                text: "hang".into(),
                images: vec![],
            })
            .await
            .expect("send 1");

        // Wait for first delta so process is live and mid-turn.
        let mut saw_delta = false;
        while let Some(ev) = stream.next().await {
            let ev = ev.expect("stream 1 event");
            if matches!(ev, TransportEvent::Stream(StreamEvent::TextDelta { .. })) {
                saw_delta = true;
                break;
            }
        }
        assert!(saw_delta, "expected first delta from hung fake CLI");

        // Interrupt and immediately drop stream -> background drain waits 150ms,
        // sees no `result`, kills the hung process, and releases `busy`.
        session.interrupt().await.expect("interrupt");
        drop(stream);

        // Next send waits for the drain timeout to kill the hung process, then
        // spawns a fresh process instead of failing with "already running".
        let mut stream2 = session
            .send(UserInput {
                text: "after-timeout".into(),
                images: vec![],
            })
            .await
            .expect("send 2 after timeout");
        let mut saw_delta2 = false;
        while let Some(ev) = stream2.next().await {
            let ev = ev.expect("stream 2 event");
            if matches!(ev, TransportEvent::Stream(StreamEvent::TextDelta { .. })) {
                saw_delta2 = true;
                break;
            }
        }
        assert!(saw_delta2, "expected delta from respawned fake CLI");
        drop(stream2);
        session.close().await;

        let raw = std::fs::read_to_string(&launch_log).expect("launch log");
        let launches: Vec<Value> = raw
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).expect("json"))
            .collect();
        assert_eq!(
            launches.len(),
            2,
            "hung process should be killed and respawned"
        );
        assert_ne!(launches[0]["pid"], launches[1]["pid"]);
    }
}
