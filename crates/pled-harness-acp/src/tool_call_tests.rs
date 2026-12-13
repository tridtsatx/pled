use agent_client_protocol::v1::schema::{SessionId as AcpSessionId, SessionUpdate};
use pled_harness_types::ids::{AgentId, CallId, PermissionId};
use pled_harness_types::protocol::Event;
use pled_harness_types::state::PermissionRequest;
use pled_harness_types::transcript::{TranscriptItem, TranscriptKind};

use super::*;
use crate::mapping::{MappingState, event_to_session_updates, permission_request_to_acp};

/// Fixture paths are absolute on the platform the tests run on.
const CWD: &str = if cfg!(windows) {
    r"C:\work\repo"
} else {
    "/work/repo"
};
const EDIT_DIFF: &str = "--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -4,4 +4,4 @@\n a\n b\n-c\n+C\n d\n";

/// `rel` (written with `/`) under the fixture root, spelled natively.
fn at(rel: &str) -> String {
    let root = if cfg!(windows) { r"C:\work" } else { "/work" };
    let sep = std::path::MAIN_SEPARATOR_STR;
    format!("{root}{sep}{}", rel.replace('/', sep))
}

fn parts(name: &str, title: &str, preview: &str) -> ToolParts {
    ToolRow {
        name,
        title,
        preview,
    }
    .parts(Path::new(CWD))
}

fn location(path: &str, line: Option<u32>) -> ToolCallLocation {
    ToolCallLocation::new(path).line(line)
}

#[test]
fn an_edit_diff_becomes_acp_diffs_and_points_at_the_first_change() {
    let parts = parts("edit", "Edit src/lib.rs", EDIT_DIFF);
    assert_eq!(
        parts.content,
        [ToolCallContent::Diff(
            Diff::new(at("repo/src/lib.rs"), "a\nb\nC\nd\n").old_text("a\nb\nc\nd\n".to_owned())
        )]
    );
    // Hunk starts at line 4 (1-based), two context lines: first change on line 6 → 5.
    assert_eq!(parts.locations, [location(&at("repo/src/lib.rs"), Some(5))]);
}

#[test]
fn a_new_file_diff_has_no_old_text() {
    let preview = "--- a/new.txt\n+++ b/new.txt\n@@ -0,0 +1,2 @@\n+one\n+two\n";
    let parts = parts("write", "Write new.txt", preview);
    assert_eq!(
        parts.content,
        [ToolCallContent::Diff(Diff::new(
            at("repo/new.txt"),
            "one\ntwo\n"
        ))]
    );
    assert_eq!(parts.locations, [location(&at("repo/new.txt"), Some(0))]);
}

#[test]
fn a_multi_file_edit_names_each_file_once() {
    let preview = "--- a/a.rs\n+++ b/a.rs\n@@ -1 +1 @@\n-a\n+A\n@@ -9 +9 @@\n-x\n+X\n--- a/b.rs\n+++ b/b.rs\n@@ -2 +2 @@\n-b\n+B\n";
    let parts = parts("multi_edit", "Multi-edit 2 files (a.rs, b.rs)", preview);
    assert_eq!(parts.content.len(), 3);
    assert_eq!(
        parts.locations,
        [
            location(&at("repo/a.rs"), Some(0)),
            location(&at("repo/b.rs"), Some(1))
        ]
    );
}

#[test]
fn a_truncated_edit_preview_stays_text_and_falls_back_to_the_title() {
    let preview = "--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1,9 +1,9 @@\n a\n\n[... 400 characters truncated ...]\n\n z\n";
    let parts = parts("edit", "Edit src/lib.rs", preview);
    assert!(matches!(
        parts.content.as_slice(),
        [ToolCallContent::Content(_)]
    ));
    assert_eq!(parts.locations, [location(&at("repo/src/lib.rs"), None)]);
}

#[test]
fn starting_call_arguments_name_the_file_and_the_read_offset() {
    let read = parts("read", "read", r#"{"path":"src/main.rs","offset":40}"#);
    assert_eq!(
        read.locations,
        [location(&at("repo/src/main.rs"), Some(39))]
    );
    let abs = at("abs/a.rs");
    let args = format!(r#"{{"files":[{{"path":{abs:?},"ops":[]}},{{"path":"b.rs","ops":[]}}]}}"#);
    let edit = parts("multi_edit", "multi_edit", &args);
    assert_eq!(
        edit.locations,
        [location(&abs, None), location(&at("repo/b.rs"), None)]
    );
}

#[test]
fn a_file_tool_title_gives_the_path_when_nothing_else_does() {
    let hosts = at("etc/hosts");
    assert_eq!(
        parts("read", "Read src/x.rs", "1#ab| fn x() {}").locations,
        [location(&at("repo/src/x.rs"), None)]
    );
    assert_eq!(
        parts("edit", &format!("Edit {hosts} (outside workspace)"), "").locations,
        [location(&hosts, None)]
    );
    // Streaming: the title is the bare tool name and the arguments are partial.
    assert!(
        parts("edit", "edit", r#"{"path":"src/x"#)
            .locations
            .is_empty()
    );
}

#[test]
fn non_file_tools_and_unresolvable_paths_have_no_locations() {
    assert!(parts("bash", "Bash cargo test", "ok").locations.is_empty());
    assert!(
        parts("grep", "grep TODO", r#"{"path":"src"}"#)
            .locations
            .is_empty()
    );
    assert!(parts("read", "Read ~/notes.md", "").locations.is_empty());
    let unknown_cwd = ToolRow {
        name: "read",
        title: "Read src/x.rs",
        preview: "",
    }
    .parts(Path::new(""));
    assert!(unknown_cwd.locations.is_empty());
}

#[test]
fn tool_call_events_carry_locations_and_diffs() {
    let mut state = MappingState::with_cwd(PathBuf::from(CWD));
    let item = TranscriptItem {
        seq: 1,
        agent: AgentId::main(),
        ts_ms: 0,
        kind: TranscriptKind::ToolCall {
            call_id: CallId::new("call_edit"),
            name: "edit".into(),
            title: "Edit src/lib.rs".into(),
            intent: None,
            status: ToolStatus::Ok,
            preview: EDIT_DIFF.into(),
            diff: None,
            duration_ms: None,
            task: None,
        },
    };
    let added = event_to_session_updates(&Event::ItemAdded(item.clone()), &mut state);
    let [SessionUpdate::ToolCall(call)] = added.as_slice() else {
        panic!("expected one tool call");
    };
    assert_eq!(call.kind, ToolKind::Edit);
    assert_eq!(call.locations, [location(&at("repo/src/lib.rs"), Some(5))]);
    assert!(matches!(
        call.content.as_slice(),
        [ToolCallContent::Diff(_)]
    ));

    let updated = event_to_session_updates(&Event::ItemUpdated(item), &mut state);
    let [SessionUpdate::ToolCallUpdate(update)] = updated.as_slice() else {
        panic!("expected one tool call update");
    };
    assert_eq!(
        update.fields.locations.as_deref(),
        Some([location(&at("repo/src/lib.rs"), Some(5))].as_slice())
    );
}

#[test]
fn an_update_without_a_known_path_keeps_the_client_locations() {
    let fields = ToolRow {
        name: "bash",
        title: "Bash ls",
        preview: "a\nb",
    }
    .update_fields(Path::new(CWD));
    assert_eq!(fields.locations, None);
}

#[test]
fn an_edit_permission_shows_its_diff() {
    let permission = PermissionRequest {
        id: PermissionId::new("perm_1"),
        agent: AgentId::main(),
        agent_name: "main".into(),
        call_id: CallId::new("call_edit"),
        tool: "edit".into(),
        title: "Edit src/lib.rs".into(),
        detail: EDIT_DIFF.into(),
        risk: None,
        created_at_ms: 0,
        project_rule: None,
    };
    let request = permission_request_to_acp(&AcpSessionId::new("s"), &permission, Path::new(CWD));
    assert!(matches!(
        request.tool_call.fields.content.as_deref(),
        Some([ToolCallContent::Diff(_)])
    ));
    assert_eq!(
        request.tool_call.fields.locations.as_deref(),
        Some([location(&at("repo/src/lib.rs"), Some(5))].as_slice())
    );
    assert_eq!(
        request.tool_call.fields.status,
        Some(agent_client_protocol::v1::schema::ToolCallStatus::Pending)
    );
}
