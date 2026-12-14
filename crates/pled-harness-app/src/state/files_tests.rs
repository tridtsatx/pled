use super::*;
use serde_json::json;

#[test]
fn test_observe_tool_item_kinds_and_badges() {
    let mut files = FilesState::new();

    // Read tool
    files.observe_tool_item(
        "read_file",
        &json!({"path": "src/main.rs"}),
        &pled_harness_types::CallId::new("t1"),
        100,
    );
    assert_eq!(files.len(), 1);
    let row = &files.rows[0];
    assert_eq!(row.path, "src/main.rs");
    assert!(row.kinds.has_read());
    assert!(!row.kinds.has_write());
    assert_eq!(row.count, 1);
    assert_eq!(row.last_ts_ms, 100);

    // Write tool on another file
    files.observe_tool_item(
        "write",
        &json!({"file_path": "src/out.txt"}),
        &pled_harness_types::CallId::new("t2"),
        200,
    );
    assert_eq!(files.len(), 2);
    let row_out = files.rows.iter().find(|r| r.path == "src/out.txt").unwrap();
    assert!(row_out.kinds.has_write());
    assert!(!row_out.kinds.has_read());

    // Edit tool on first file (accumulates kinds & count)
    files.observe_tool_item(
        "edit_file",
        &json!({"path": "src/main.rs"}),
        &pled_harness_types::CallId::new("t3"),
        300,
    );
    assert_eq!(files.len(), 2);
    let row_main = files.rows.iter().find(|r| r.path == "src/main.rs").unwrap();
    assert!(row_main.kinds.has_read());
    assert!(row_main.kinds.has_edit());
    assert!(!row_main.kinds.has_write());
    assert_eq!(row_main.count, 2);
    assert_eq!(row_main.last_ts_ms, 300);

    // Search tool (grep) with dir
    files.observe_tool_item(
        "grep",
        &json!({"dir": "crates/"}),
        &pled_harness_types::CallId::new("t4"),
        400,
    );
    let row_dir = files.rows.iter().find(|r| r.path == "crates/").unwrap();
    assert!(row_dir.kinds.has_search());
}

#[test]
fn test_observe_paths_array() {
    let mut files = FilesState::new();
    files.observe_tool_item(
        "glob",
        &json!({"paths": ["file_a.rs", "file_b.rs"]}),
        &pled_harness_types::CallId::new("t5"),
        500,
    );
    assert_eq!(files.len(), 2);
    assert!(files.rows.iter().any(|r| r.path == "file_a.rs"));
    assert!(files.rows.iter().any(|r| r.path == "file_b.rs"));
}

#[test]
fn a_pled_doc_read_lists_no_file() {
    let mut files = FilesState::new();
    let input = title_input("read", "Read pled://docs/subagents");
    files.observe_tool_item("read", &input, &pled_harness_types::CallId::new("t6"), 100);
    files.observe_tool_item(
        "read",
        &json!({"path": "pled://docs"}),
        &pled_harness_types::CallId::new("t7"),
        110,
    );
    assert!(files.is_empty());
    files.observe_tool_item(
        "read",
        &json!({"path": "src/pled.rs"}),
        &pled_harness_types::CallId::new("t8"),
        120,
    );
    assert_eq!(files.len(), 1);
}

#[test]
fn test_ignore_mcp_and_unknown_tools() {
    let mut files = FilesState::new();
    // MCP tool ignored
    files.observe_tool_item(
        "server__read",
        &json!({"path": "file.rs"}),
        &pled_harness_types::CallId::new("t9"),
        100,
    );
    assert_eq!(files.len(), 0);

    // Unknown tool ignored
    files.observe_tool_item(
        "bash",
        &json!({"command": "cargo build"}),
        &pled_harness_types::CallId::new("t10"),
        200,
    );
    assert_eq!(files.len(), 0);
}

#[test]
fn test_eviction_cap_at_500() {
    let mut files = FilesState::new();
    for i in 0..550 {
        let path = format!("file_{i}.rs");
        files.observe_tool_item(
            "read",
            &json!({"path": path}),
            &pled_harness_types::CallId::new("t11"),
            i as u64,
        );
    }
    assert_eq!(files.len(), MAX_FILES);
    // Oldest 50 files (ts 0..50) should have been evicted
    assert!(!files.rows.iter().any(|r| r.path == "file_0.rs"));
    assert!(!files.rows.iter().any(|r| r.path == "file_49.rs"));
    assert!(files.rows.iter().any(|r| r.path == "file_50.rs"));
    assert!(files.rows.iter().any(|r| r.path == "file_549.rs"));
}

#[test]
fn test_apply_diff_folds_stats_once_per_call() {
    let mut files = FilesState::new();
    files.observe_tool_item(
        "write",
        &json!({"path": "src/new.rs"}),
        &pled_harness_types::CallId::new("t12"),
        100,
    );
    let call = CallId::new("call_1");

    files.apply_diff(
        "write",
        &json!({"path": "src/new.rs"}),
        &call,
        DiffStat {
            added: 12,
            removed: 0,
        },
        150,
    );
    let row = &files.rows[0];
    assert_eq!((row.added, row.removed), (12, 0));
    assert!(row.has_diff);
    assert!(row.created, "an all-add first diff means the file is new");

    // The same completed item arriving again must not double-count.
    files.apply_diff(
        "write",
        &json!({"path": "src/new.rs"}),
        &call,
        DiffStat {
            added: 12,
            removed: 0,
        },
        160,
    );
    assert_eq!(files.rows[0].added, 12);
}

#[test]
fn test_apply_diff_accumulates_and_marks_existing() {
    let mut files = FilesState::new();
    files.observe_tool_item(
        "edit",
        &json!({"path": "src/main.rs"}),
        &pled_harness_types::CallId::new("t13"),
        100,
    );
    files.apply_diff(
        "edit",
        &json!({"path": "src/main.rs"}),
        &CallId::new("call_1"),
        DiffStat {
            added: 4,
            removed: 2,
        },
        150,
    );
    files.apply_diff(
        "edit",
        &json!({"path": "src/main.rs"}),
        &CallId::new("call_2"),
        DiffStat {
            added: 1,
            removed: 3,
        },
        200,
    );
    let row = &files.rows[0];
    assert_eq!((row.added, row.removed), (5, 5));
    assert!(row.has_diff);
    assert!(!row.created);
    assert_eq!(row.last_ts_ms, 200);
}

#[test]
fn an_out_of_order_touch_does_not_make_a_file_look_older() {
    let mut files = FilesState::new();
    files.observe_tool_item(
        "read",
        &json!({"path": "a.rs"}),
        &pled_harness_types::CallId::new("t14"),
        200,
    );
    files.observe_tool_item(
        "read",
        &json!({"path": "a.rs"}),
        &pled_harness_types::CallId::new("t15"),
        100,
    );
    assert_eq!(files.rows[0].last_ts_ms, 200);
}

#[test]
fn test_apply_diff_ignores_reads_and_missing_rows() {
    let mut files = FilesState::new();
    files.observe_tool_item(
        "read",
        &json!({"path": "src/main.rs"}),
        &pled_harness_types::CallId::new("t16"),
        100,
    );
    files.apply_diff(
        "read",
        &json!({"path": "src/main.rs"}),
        &CallId::new("call_1"),
        DiffStat {
            added: 1,
            removed: 0,
        },
        150,
    );
    assert!(!files.rows[0].has_diff, "a read call carries no diff");
    assert_eq!(files.len(), 1);
}

/// A streamed call's `ItemAdded` is titled by the bare tool name, and a
/// multi-file call's never names its files: the finished write makes the row.
#[test]
fn a_finished_write_makes_the_row_its_item_added_did_not() {
    let mut files = FilesState::new();
    files.observe_tool_item(
        "edit",
        &title_input("edit", "edit"),
        &pled_harness_types::CallId::new("t17"),
        100,
    );
    assert_eq!(files.len(), 0);
    let diff = DiffStat {
        added: 3,
        removed: 1,
    };
    files.apply_diff(
        "edit",
        &json!({"path": "late.rs"}),
        &CallId::new("c"),
        diff,
        160,
    );
    files.apply_diff(
        "edit",
        &json!({"path": "late.rs"}),
        &CallId::new("c"),
        diff,
        170,
    );
    assert_eq!(files.len(), 1);
    let row = &files.rows[0];
    assert_eq!((row.path.as_str(), row.count), ("late.rs", 1));
    assert!(row.kinds.has_edit());
    assert_eq!((row.added, row.removed), (3, 1));
}

#[test]
fn a_multi_file_call_lists_each_file_without_its_summed_stat() {
    let mut files = FilesState::new();
    files.observe_tool_item(
        "edit",
        &json!({"path": "a.rs"}),
        &pled_harness_types::CallId::new("t18"),
        100,
    );
    let input = title_input("multi_edit", "Multi-edit 2 files (a.rs, src/b.rs)");
    let diff = DiffStat {
        added: 7,
        removed: 2,
    };
    files.apply_diff("multi_edit", &input, &CallId::new("m"), diff, 150);
    files.apply_diff("multi_edit", &input, &CallId::new("m"), diff, 160);
    assert_eq!(files.len(), 2);
    for row in &files.rows {
        assert_eq!((row.added, row.removed), (0, 0), "{}", row.path);
        assert!(!row.has_diff, "{}", row.path);
        assert!(row.kinds.has_edit(), "{}", row.path);
    }
    let b = files.rows.iter().find(|r| r.path == "src/b.rs").unwrap();
    assert_eq!(b.count, 1);
    assert_eq!(b.last_ts_ms, 150);
}

#[test]
fn title_input_reads_the_multi_file_subject_and_skips_globs() {
    assert_eq!(
        title_input("edit", "Edit a/b.rs"),
        json!({"path": "a/b.rs"})
    );
    assert_eq!(
        title_input("edit", "Edit 3 files (a, b c, d)"),
        json!({"paths": ["a", "b c", "d"]})
    );
    // Past eight files the subject sums up the rest: not every file is named.
    assert_eq!(
        title_input(
            "edit",
            "Edit 10 files (a, b, c, d, e, f, g, h, +2 more; set 00ff00ff00ff00ff)"
        ),
        json!({"paths": []})
    );
    assert_eq!(title_input("edit", "edit src/**/*.rs"), json!({}));
    assert_eq!(title_input("multi_edit", "multi_edit"), json!({"path": ""}));
}

#[test]
fn test_title_path_arg() {
    assert_eq!(title_path_arg("write", "Write src/x.rs"), "src/x.rs");
    assert_eq!(title_path_arg("edit", "Edit a/b.rs"), "a/b.rs");
    assert_eq!(title_path_arg("read", "Read top.rs"), "top.rs");
    // A title that is just the verb stays whole.
    assert_eq!(title_path_arg("write", "Write"), "Write");
}

/// Core announces one call several times (`ItemAdded` is an upsert: on stream
/// start, then with its title, then when it runs): the row counts it once.
#[test]
fn repeated_announcements_of_one_call_count_once() {
    let mut files = FilesState::new();
    let call = CallId::new("call_1");
    for ts in [100, 110, 120] {
        files.observe_tool_item("write", &json!({"path": "src/new.rs"}), &call, ts);
    }
    files.observe_tool_item(
        "edit",
        &json!({"path": "src/new.rs"}),
        &CallId::new("call_2"),
        130,
    );
    assert_eq!(files.rows[0].count, 2);
    assert_eq!(files.rows[0].last_ts_ms, 130);
}
