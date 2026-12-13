use super::*;

#[test]
fn parses_clippy_diagnostics_with_ansi_snippets_marks_and_help() {
    let raw = "\
\x1b[1;32m    Checking\x1b[0m pled-harness-types v1.1.0 (crates/pled-harness-types)
\x1b[1;32m    Checking\x1b[0m pled-harness-tui v1.1.0 (crates/pled-harness-tui)
\x1b[1;31merror\x1b[0m: this `if` has identical blocks
   \x1b[1;34m-->\x1b[0m crates/pled-harness-tui/src/model_picker.rs:211:9
    |
210 |         let width = if self.compact {
211 |             area.width - 2
    |             \x1b[1;31m^^^^^^^^^^^^^^\x1b[0m \x1b[1;31msame as the else branch\x1b[0m
212 |         } else {
    |
    = help: for further information visit https://rust-lang.org/rust-clippy/master/index.html#if_same_then_else
    = help: drop the `if`: both branches compute `area.width - 2`

\x1b[1;33mwarning\x1b[0m: unused variable: `width`
   --> crates/pled-harness-tui/src/model_picker.rs:203:13
    |
203 |         let width = list.width;
    |             ^^^^^ help: if this is intentional, prefix it with an underscore: `_width`
    |
    = note: `#[warn(unused_variables)]` on by default

\x1b[1;31merror\x1b[0m: could not compile `pled-harness-tui` (lib) due to 1 previous error; 1 warning emitted
";

    let clean = crate::transcript::tools::ansi::strip_ansi(raw);
    let view = parse_cargo_diagnostics(&clean).expect("parses clippy output");
    assert_eq!(view.error_count, 1);
    assert_eq!(view.warning_count, 1);
    assert_eq!(view.note.as_deref(), Some("checked 2 crates"));
    assert_eq!(view.items.len(), 2);

    let err = &view.items[0];
    assert_eq!(err.level, DiagnosticLevel::Error);
    assert_eq!(err.code.as_deref(), Some("clippy::if_same_then_else"));
    assert_eq!(err.message, "this `if` has identical blocks");
    assert_eq!(
        err.file.as_deref(),
        Some("crates/pled-harness-tui/src/model_picker.rs")
    );
    assert_eq!(err.line, Some(211));
    assert_eq!(err.column, Some(9));
    let snip = err.snippet.as_ref().expect("has snippet");
    assert_eq!(snip.lines.len(), 3);
    assert_eq!(snip.lines[1].line_number, Some(211));
    assert_eq!(snip.lines[1].marks.len(), 1);
    assert_eq!(snip.lines[1].marks[0].from_col, 12);
    assert_eq!(snip.lines[1].marks[0].to_col, 26);
    assert_eq!(
        snip.lines[1].marks[0].label.as_deref(),
        Some("same as the else branch")
    );
    assert_eq!(
        err.helps,
        vec!["drop the `if`: both branches compute `area.width - 2`"]
    );

    let warn = &view.items[1];
    assert_eq!(warn.level, DiagnosticLevel::Warning);
    assert_eq!(warn.code.as_deref(), Some("unused_variables"));
}

#[test]
fn parses_clean_check_and_truncated_error() {
    let clean = "\
    Checking pled-harness-gui v1.1.0 (crates/pled-harness-gui)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.42s
";
    let clean_view = parse_cargo_diagnostics(clean).expect("parses clean check");
    assert_eq!(clean_view.error_count, 0);
    assert_eq!(clean_view.warning_count, 0);
    assert_eq!(clean_view.duration.as_deref(), Some("0.42s"));
    assert!(clean_view.items.is_empty());

    let truncated = "\
error[E0308]: mismatched types
  --> src/main.rs:10:5
   |
10 |     \"hello\"";
    let trunc_view = parse_cargo_diagnostics(truncated).expect("parses truncated diagnostic");
    assert_eq!(trunc_view.error_count, 1);
    assert_eq!(trunc_view.items[0].code.as_deref(), Some("E0308"));
    assert_eq!(
        trunc_view.items[0].snippet.as_ref().expect("snip").lines[0].text,
        "    \"hello\""
    );
}
