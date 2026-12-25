use super::*;

fn painted(shown: &BashText, paint: BashPaint) -> Vec<&str> {
    shown
        .runs
        .iter()
        .filter(|(_, p)| *p == paint)
        .map(|(range, _)| &shown.text[range.clone()])
        .collect()
}

fn assert_runs_are_sound(shown: &BashText) {
    let mut at = 0;
    for (range, _) in &shown.runs {
        assert!(range.start >= at && range.start < range.end, "{shown:?}");
        assert!(range.end <= shown.text.len(), "{shown:?}");
        assert!(shown.text.is_char_boundary(range.start) && shown.text.is_char_boundary(range.end));
        at = range.end;
    }
}

#[test]
fn the_program_is_highlighted_by_role() {
    let shown = bash_text("grep -rn \"todo\" src | wc -l", false);
    assert_eq!(shown.text, "grep -rn \"todo\" src | wc -l");
    assert_eq!(
        painted(&shown, BashPaint::Role(BashRole::Command)),
        ["grep", "wc"]
    );
    assert_eq!(
        painted(&shown, BashPaint::Role(BashRole::Flag)),
        ["-rn", "-l"]
    );
    assert_eq!(
        painted(&shown, BashPaint::Role(BashRole::String)),
        ["\"todo\""]
    );
    assert_eq!(painted(&shown, BashPaint::Role(BashRole::Operator)), ["|"]);
    assert_runs_are_sound(&shown);
}

#[test]
fn a_leading_cd_reads_dim_and_assignments_read_as_variables() {
    let shown = bash_text("cd \"my dir\" && RUST_LOG=debug cargo test", false);
    assert_eq!(shown.text, "cd my dir && RUST_LOG=debug cargo test");
    assert_eq!(painted(&shown, BashPaint::Dim), ["cd my dir && "]);
    assert_eq!(
        painted(&shown, BashPaint::Role(BashRole::Variable)),
        ["RUST_LOG="]
    );
    assert_eq!(
        painted(&shown, BashPaint::Role(BashRole::Command)),
        ["cargo"]
    );
    assert_runs_are_sound(&shown);
}

#[test]
fn a_header_keeps_the_first_line_and_marks_the_rest() {
    let shown = bash_text("set -e\n\nD=/tmp/x; rm -rf \"$D\"", true);
    assert_eq!(shown.text, "set -e …");
    assert_eq!(bash_text("ls\n", true).text, "ls");
    assert_eq!(bash_text("  \n ls -la \n", true).text, "ls -la");
    assert_eq!(bash_text("set -e\nls", false).text, "set -e\nls");
    assert_eq!(bash_text("echo a\recho b", true).text, "echo a …");
}

#[test]
fn multiline_cd_and_env_values_stay_on_one_line_in_header_mode() {
    for cmd in [
        "cd 'dir\nline2' && ls",
        "cd \"dir\nline2\" && ls",
        "cd 'dir\rline2' && ls",
        "FOO='val\nline2' cargo test",
        "FOO=\"val\nline2\" cargo test",
        "FOO=\"val\rline2\" cargo test",
        "cd /tmp && MSG='hello\nworld' echo $MSG",
        "cd /tmp && MSG=\"hello\\\nworld\" echo $MSG",
    ] {
        let shown = bash_text(cmd, true);
        assert!(!shown.text.contains('\n'), "{cmd:?} -> {:?}", shown.text);
        assert!(!shown.text.contains('\r'), "{cmd:?} -> {:?}", shown.text);
        assert!(shown.text.ends_with(" …"), "{cmd:?} -> {:?}", shown.text);
        assert_runs_are_sound(&shown);
    }
}

#[test]
fn a_command_cut_off_while_streaming_never_breaks_the_runs() {
    let full = "cd /tmp/x && FOO=1 BAR=\"a b\" cargo test -p é \"unterminated";
    for end in (0..=full.len()).filter(|i| full.is_char_boundary(*i)) {
        for single_line in [false, true] {
            assert_runs_are_sound(&bash_text(&full[..end], single_line));
        }
    }
    assert_eq!(bash_text("", true), BashText::default());
}

#[test]
fn take_timed_out_drops_the_marker_line_and_reports_it() {
    let (timed_out, rest) = take_timed_out("started\n[timed out after 30s, killed]".to_owned());
    assert!(timed_out);
    assert_eq!(rest, "started");

    let (timed_out, rest) = take_timed_out("ok\n[exit code 1]".to_owned());
    assert!(!timed_out);
    assert_eq!(rest, "ok\n[exit code 1]");
}

#[test]
fn a_timed_out_bash_call_maps_to_a_row_with_the_flag_and_no_exit_code() {
    use pled_harness_types::ids::CallId;
    use pled_harness_types::transcript::{ToolStatus, TranscriptKind};

    use super::super::model::{ToolCallRow, ToolRowStatus};

    let item = TranscriptKind::ToolCall {
        call_id: CallId::new("call_t"),
        name: "bash".to_owned(),
        title: "Bash sleep 30".to_owned(),
        intent: None,
        status: ToolStatus::Error,
        preview: "started\n[timed out after 1s, killed]".to_owned(),
        diff: None,
        duration_ms: Some(1_000),
        task: None,
    };
    let row = ToolCallRow::from_transcript(&item).expect("tool call maps");
    assert_eq!(row.status, ToolRowStatus::Failed);
    assert!(row.timed_out);
    assert_eq!(row.exit_code, None);
    assert_eq!(row.output, "started", "the marker is a chip, not output");

    let ok = TranscriptKind::ToolCall {
        call_id: CallId::new("call_ok"),
        name: "bash".to_owned(),
        title: "Bash true".to_owned(),
        intent: None,
        status: ToolStatus::Ok,
        preview: "fine".to_owned(),
        diff: None,
        duration_ms: None,
        task: None,
    };
    assert!(!ToolCallRow::from_transcript(&ok).expect("maps").timed_out);
}
