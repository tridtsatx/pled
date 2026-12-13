use super::*;

fn lines(text: &str) -> Vec<String> {
    text.lines().map(str::to_owned).collect()
}

#[test]
fn a_json_block_in_mixed_output_is_cut_out_whole() {
    let out = lines(
        "clean\nv1.14.7 missing\n{\n  \"schemaVersion\": 2,\n  \"mediaType\": \"application/vnd.oci.image.index.v1+json\",\n  \"manifests\": [\n    { \"size\": 1 }\n  ]\n}\ndone",
    );
    assert_eq!(
        split_json_blocks(&out),
        vec![
            LogSegment::Text(0..2),
            LogSegment::Json(2..9),
            LogSegment::Text(9..10),
        ]
    );
}

#[test]
fn brackets_inside_strings_do_not_close_a_block() {
    let out = lines("{\n  \"a\": \"}]\\\"}\"\n}");
    assert_eq!(split_json_blocks(&out), vec![LogSegment::Json(0..3)]);
}

#[test]
fn a_one_line_value_and_back_to_back_blocks_are_blocks() {
    let out = lines("{\"a\": 1}\n[1, 2]\nplain");
    assert_eq!(
        split_json_blocks(&out),
        vec![
            LogSegment::Json(0..1),
            LogSegment::Json(1..2),
            LogSegment::Text(2..3),
        ]
    );
}

#[test]
fn log_lines_that_only_look_like_json_stay_text() {
    let out =
        lines("[INFO] starting\n{ not json\nsecond line\n[2024-01-01] ok\n{\"x\": 1} trailing");
    assert_eq!(split_json_blocks(&out), vec![LogSegment::Text(0..5)]);
}

#[test]
fn a_block_still_being_written_stays_text() {
    let out = lines("start\n{\n  \"a\": 1,");
    assert_eq!(split_json_blocks(&out), vec![LogSegment::Text(0..3)]);
}

#[test]
fn a_block_over_the_cap_stays_text() {
    let big = format!("\"{}\"", "x".repeat(MAX_BLOCK_BYTES));
    let out = vec!["[".to_owned(), big, "]".to_owned()];
    assert_eq!(split_json_blocks(&out), vec![LogSegment::Text(0..3)]);
}

#[test]
fn empty_output_has_no_segments() {
    assert!(split_json_blocks(&[]).is_empty());
}

#[test]
fn the_problems_tab_keeps_error_warning_failure_and_panic_lines() {
    for kept in ["Error: x", "warning: y", "test FAILED", "thread panicked"] {
        assert!(is_problem_line(kept), "{kept}");
    }
    assert!(!is_problem_line("clean"));
}
