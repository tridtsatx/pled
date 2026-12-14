use std::path::PathBuf;

use pled_harness_types::ids::{CallId, TaskId};
use pled_harness_types::transcript::{DiffStat, ToolStatus};
use pled_harness_types::{AgentId, ToolCallDetails, ToolFilePatch, TranscriptKind};

use super::*;

#[test]
fn maps_transcript_tool_call_with_exit_code_and_ansi() {
    let item = TranscriptKind::ToolCall {
        call_id: CallId::new("call_1"),
        name: "bash".to_owned(),
        title: "Bash cargo test -p pled-harness-gui".to_owned(),
        intent: Some("run gui tests".to_owned()),
        status: ToolStatus::Error,
        preview: "\x1b[31mFAILED\x1b[0m\n[exit code 101]".to_owned(),
        diff: None,
        duration_ms: Some(2_450),
        task: None,
    };

    let row = ToolCallRow::from_transcript(&item).expect("tool call maps");
    assert_eq!(row.id, "call_1");
    assert_eq!(row.kind, ToolKind::Bash);
    assert_eq!(row.status, ToolRowStatus::Failed);
    assert_eq!(
        row.command.as_deref(),
        Some("cargo test -p pled-harness-gui")
    );
    assert_eq!(row.exit_code, Some(101));
    assert_eq!(row.output, "FAILED");
    assert_eq!(row.meta.as_deref(), Some("run gui tests"));
    assert_eq!(row.duration_ms, Some(2_450));
}

#[test]
fn maps_running_tool_call_from_streaming_json_args() {
    let item = TranscriptKind::ToolCall {
        call_id: CallId::new("call_2"),
        name: "write".to_owned(),
        title: "write".to_owned(),
        intent: None,
        status: ToolStatus::Running,
        preview:
            "{\"path\": \"src/main.rs\", \"content\": \"fn main() {\\n    println!(\\\"hi\\\");"
                .to_owned(),
        diff: None,
        duration_ms: None,
        task: None,
    };

    let row = ToolCallRow::from_transcript(&item).expect("running tool maps");
    assert_eq!(row.kind, ToolKind::Edit);
    assert_eq!(row.status, ToolRowStatus::Running);
    assert_eq!(row.summary, "src/main.rs");
    assert_eq!(row.output, "fn main() {\n    println!(\"hi\");");
    assert!(row.is_new_file);
}

#[test]
fn with_details_hydrates_command_cwd_output_and_patches() {
    let item = TranscriptKind::ToolCall {
        call_id: CallId::new("call_3"),
        name: "edit".to_owned(),
        title: "Edit src/lib.rs".to_owned(),
        intent: None,
        status: ToolStatus::Ok,
        preview: "ok".to_owned(),
        diff: Some(DiffStat {
            added: 3,
            removed: 1,
        }),
        duration_ms: Some(15),
        task: None,
    };

    let arguments = serde_json::from_str(
        r#"{"path": "crates/pled-harness-gui/src/lib.rs", "cwd": "/work/codeapp"}"#,
    )
    .expect("valid json");

    let details = ToolCallDetails {
        agent: AgentId::main(),
        call_id: CallId::new("call_3"),
        name: "edit".to_owned(),
        arguments,
        arguments_truncated: false,
        result: Some("updated crates/pled-harness-gui/src/lib.rs".to_owned()),
        is_error: false,
        result_truncated: false,
        images: Vec::new(),
        patches: vec![ToolFilePatch {
            path: PathBuf::from("crates/pled-harness-gui/src/lib.rs"),
            before: Some("pub mod fonts;".to_owned()),
            after: Some("pub mod fonts;\npub mod transcript;".to_owned()),
            before_hash: "abc".to_owned(),
            after_hash: "def".to_owned(),
            truncated: false,
            binary: false,
            before_bytes: Some(14),
            after_bytes: Some(34),
        }],
        truncated: false,
    };

    let row = ToolCallRow::from_transcript(&item)
        .expect("maps")
        .with_details(&details);
    assert_eq!(row.cwd.as_deref(), Some("/work/codeapp"));
    assert_eq!(row.summary, "crates/pled-harness-gui/src/lib.rs");
    assert_eq!(row.patches.len(), 1);
    assert_eq!(row.diff_stats, Some((3, 1)));
}

#[test]
fn group_consecutive_calls_collapses_runs_and_breaks_on_errors_or_bash() {
    let rows = vec![
        ToolCallRow::new("c1", "grep", ToolRowStatus::Ok).summary("SURFACE_MIX"),
        ToolCallRow::new("c2", "read", ToolRowStatus::Ok).summary("src/theme.rs"),
        ToolCallRow::new("c3", "ls", ToolRowStatus::Running).summary("src/"),
        ToolCallRow::new("c4", "bash", ToolRowStatus::Ok).command("cargo test"),
        ToolCallRow::new("c5", "read", ToolRowStatus::Ok).summary("src/lib.rs"),
        ToolCallRow::new("c6", "read", ToolRowStatus::Failed).summary("missing.rs"),
    ];

    let entries = group_consecutive_calls(rows);
    assert_eq!(entries.len(), 4);

    match &entries[0] {
        GroupedTranscriptEntry::Group(g) => {
            assert_eq!(g.summary, "1 search · 1 read · 1 list");
            assert_eq!(g.items.len(), 3);
            assert!(g.is_live());
        }
        GroupedTranscriptEntry::Single(_) => panic!("expected first run to group"),
    }
    assert!(matches!(entries[1], GroupedTranscriptEntry::Single(_)));
    assert!(matches!(entries[2], GroupedTranscriptEntry::Single(_)));
    assert!(matches!(entries[3], GroupedTranscriptEntry::Single(_)));
}

#[test]
fn formats_durations_and_background_task_mapping() {
    assert_eq!(format_duration_ms(0), "<1ms");
    assert_eq!(format_duration_ms(42), "42ms");
    assert_eq!(format_duration_ms(1_340), "1.3s");
    assert_eq!(format_duration_ms(72_000), "1m 12s");

    let bg = TranscriptKind::ToolCall {
        call_id: CallId::new("c_bg"),
        name: "bash".to_owned(),
        title: "bash cargo test --workspace".to_owned(),
        intent: None,
        status: ToolStatus::Backgrounded,
        preview: String::new(),
        diff: None,
        duration_ms: None,
        task: Some(TaskId::new("tsk_3")),
    };
    let row = ToolCallRow::from_transcript(&bg).expect("maps bg");
    assert_eq!(row.status, ToolRowStatus::Backgrounded);
    assert_eq!(
        row.background_task.as_ref().map(|t| t.id.as_str()),
        Some("tsk_3")
    );
}

fn running_write(preview: &str) -> ToolCallRow {
    let item = TranscriptKind::ToolCall {
        call_id: CallId::new("call_w"),
        name: "write".to_owned(),
        title: "write".to_owned(),
        intent: None,
        status: ToolStatus::Running,
        preview: preview.to_owned(),
        diff: None,
        duration_ms: None,
        task: None,
    };
    ToolCallRow::from_transcript(&item).expect("running write maps")
}

#[test]
fn content_streamed_before_the_path_stays_out_of_the_header() {
    // Models often emit `content` first: until `path` lands the header stays bare.
    let row = running_write("{\"content\": \"<!doctype html>\\n<html lang=\\\"ru\\\">\\n<head>");
    assert_eq!(row.summary, "");
    assert_eq!(row.output, "<!doctype html>\n<html lang=\"ru\">\n<head>");

    let row = running_write("{\"content\": \"<p>hi</p>\", \"path\": \"/tmp/a/index.html\"}");
    assert_eq!(row.summary, "/tmp/a/index.html");
}

#[test]
fn generic_fallback_summary_is_one_line() {
    let item = TranscriptKind::ToolCall {
        call_id: CallId::new("call_o"),
        name: "custom_tool".to_owned(),
        title: "custom_tool".to_owned(),
        intent: None,
        status: ToolStatus::Running,
        preview: "{\"note\": \"\\n  first line\\nsecond line\"}".to_owned(),
        diff: None,
        duration_ms: None,
        task: None,
    };
    let row = ToolCallRow::from_transcript(&item).expect("maps");
    assert_eq!(row.summary, "first line");
}

#[test]
fn streamed_content_decodes_unicode_escapes_and_waits_on_cut_ones() {
    let row = running_write("{\"content\": \"a\\u003cb\\u003e \\u00e9 \\ud83d\\ude00!\"}");
    assert_eq!(row.output, "a<b> é 😀!");

    // The text ends inside an escape: nothing half-decoded leaks into the preview.
    assert_eq!(running_write("{\"content\": \"ab\\u00").output, "ab");
    assert_eq!(running_write("{\"content\": \"ab\\ud83d").output, "ab");
    assert_eq!(running_write("{\"content\": \"ab\\ud83d\\ude").output, "ab");
    assert_eq!(running_write("{\"content\": \"ab\\").output, "ab");
    // A lone high surrogate that is followed by something else degrades to U+FFFD.
    assert_eq!(
        running_write("{\"content\": \"\\ud83dx\"}").output,
        "\u{FFFD}x"
    );
}

/// Rows restored from a session that used the tools since merged into `memory` and `bash`
/// (or hidden, `multi_edit`) keep the kind they were drawn with.
#[test]
fn rows_of_old_merged_tool_names_keep_their_kind() {
    for name in ["memory_read", "memory_recall", "memory_list"] {
        assert_eq!(ToolKind::from_tool_name(name), ToolKind::Read, "{name}");
    }
    for name in ["memory_write", "memory_forget", "multi_edit"] {
        assert_eq!(ToolKind::from_tool_name(name), ToolKind::Edit, "{name}");
    }
    assert_eq!(ToolKind::from_tool_name("util"), ToolKind::Other);
    assert_eq!(ToolKind::from_tool_name("memory"), ToolKind::Other);
}
