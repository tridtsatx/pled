use super::*;

#[test]
fn parses_hunks_with_context_and_both_sides() {
    let diff = "--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1,3 +1,3 @@\n fn a() {}\n-fn b() {}\n+fn b() -> u8 { 0 }\n fn c() {}\n@@ -10 +10,2 @@\n-x\n+y\n+z\n";
    let hunks = parse(diff).unwrap();
    assert_eq!(hunks.len(), 2);
    assert_eq!(hunks[0].path, "src/lib.rs");
    assert_eq!((hunks[0].old_start, hunks[0].new_start), (1, 1));
    assert_eq!(hunks[0].old_text, "fn a() {}\nfn b() {}\nfn c() {}\n");
    assert_eq!(
        hunks[0].new_text,
        "fn a() {}\nfn b() -> u8 { 0 }\nfn c() {}\n"
    );
    assert_eq!((hunks[1].old_start, hunks[1].old_len), (10, 1));
    assert_eq!(hunks[1].old_text, "x\n");
    assert_eq!(hunks[1].new_text, "y\nz\n");
}

#[test]
fn a_line_that_looks_like_a_header_inside_a_hunk_is_content() {
    let diff =
        "--- a/notes.md\n+++ b/notes.md\n@@ -1,2 +0,0 @@\n--- removed rule\n-++ also removed\n";
    let hunks = parse(diff).unwrap();
    assert_eq!(hunks[0].old_text, "-- removed rule\n++ also removed\n");
    assert_eq!(hunks[0].new_text, "");
}

#[test]
fn new_file_preamble_is_skipped_and_old_side_is_empty() {
    let diff = "new file, 2 lines\n--- a/new.txt\n+++ b/new.txt\n@@ -0,0 +1,2 @@\n+one\n+two\n";
    let hunks = parse(diff).unwrap();
    assert_eq!((hunks[0].old_start, hunks[0].old_len), (0, 0));
    assert_eq!(hunks[0].new_start, 1);
    assert_eq!(hunks[0].new_text, "one\ntwo\n");
}

#[test]
fn no_newline_marker_trims_the_side_it_follows() {
    let diff = "--- a/f\n+++ b/f\n@@ -1 +1 @@\n-old\n\\ No newline at end of file\n+new\n\\ No newline at end of file\n";
    let hunks = parse(diff).unwrap();
    assert_eq!(hunks[0].old_text, "old");
    assert_eq!(hunks[0].new_text, "new");
}

#[test]
fn several_files_each_keep_their_path() {
    let diff = "--- a/a.rs\n+++ b/a.rs\n@@ -1 +1 @@\n-a\n+A\n--- a/b.rs\n+++ b/b.rs\n@@ -2 +2 @@\n-b\n+B\n";
    let paths: Vec<_> = parse(diff)
        .unwrap()
        .into_iter()
        .map(|hunk| hunk.path)
        .collect();
    assert_eq!(paths, ["a.rs", "b.rs"]);
}

#[test]
fn a_truncated_preview_is_not_a_diff() {
    let diff =
        "--- a/f\n+++ b/f\n@@ -1,4 +1,4 @@\n a\n-b\n\n[... 120 characters truncated ...]\n\n+d\n";
    assert_eq!(parse(diff), None);
    // Cut right at a hunk boundary: the marker is not a header.
    let diff = "--- a/f\n+++ b/f\n@@ -1 +1 @@\n-a\n+b\n\n[... 9 characters truncated ...]\n\n";
    assert_eq!(parse(diff), None);
    // Ends before the header's count is met.
    assert_eq!(parse("--- a/f\n+++ b/f\n@@ -1,2 +1,2 @@\n a\n"), None);
}

#[test]
fn plain_text_is_not_a_diff() {
    assert_eq!(parse("Edited src/x.rs: 1 replacement(s)"), None);
    assert_eq!(parse(""), None);
    assert_eq!(parse("--- a/f\n+++ b/f\n"), None);
}
