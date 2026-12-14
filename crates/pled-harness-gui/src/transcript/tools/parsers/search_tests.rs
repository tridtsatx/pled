use super::*;

#[test]
fn parses_ripgrep_matches_and_ls_entries() {
    let rg = "\
crates/pled-harness-gui/src/theme/resolve.rs:66: const SURFACE_MIX: f32 = 0.35;
crates/pled-harness-gui/src/theme/resolve.rs:71:         p.surface = Some(mix(p.selected_bg, p.faint, SURFACE_MIX));
crates/pled-harness-gui/src/theme.rs:21:         surface: derive(SURFACE_MIX),
";
    let groups = parse_search_matches(rg)
        .expect("parses search matches")
        .groups;
    assert_eq!(groups.len(), 2);
    assert_eq!(
        groups[0].path,
        "crates/pled-harness-gui/src/theme/resolve.rs"
    );
    assert_eq!(groups[0].matches.len(), 2);
    assert_eq!(groups[0].matches[0].line_number, 66);

    let ls = "total 16\nmod.rs\ntool_row.rs\n";
    let entries = parse_list_entries(ls);
    assert_eq!(entries, vec!["mod.rs", "tool_row.rs"]);
}

fn line(line_number: usize, text: &str, is_match: bool, gap_before: bool) -> SearchMatchLine {
    SearchMatchLine {
        line_number,
        text: text.to_owned(),
        is_match,
        gap_before,
    }
}

#[test]
fn grep_tool_hits_group_by_file_in_order_with_shared_indent_stripped() {
    // The shape the builtin `grep` tool emits: `path:N:line`, files in walk order.
    let out = "\
crates/pled-harness-app/src/state/events.rs:152:            Event::ItemAdded(item) => {
crates/pled-harness-app/src/state/events.rs:205:                note_main_delta(state, &agent, &text, now);
crates/my-crate/src/lib.rs:3:pub fn f() {}
— stopped at max_results=3; more matches may exist, narrow `path`/`glob` or raise `max_results`";
    let parsed = parse_search_matches(out).expect("parses");
    assert_eq!(parsed.groups.len(), 2);
    assert_eq!(
        parsed.groups[0].path,
        "crates/pled-harness-app/src/state/events.rs"
    );
    assert_eq!(
        parsed.groups[0].matches,
        vec![
            line(152, "Event::ItemAdded(item) => {", true, false),
            line(
                205,
                "    note_main_delta(state, &agent, &text, now);",
                true,
                false
            ),
        ]
    );
    assert_eq!(parsed.groups[1].path, "crates/my-crate/src/lib.rs");
    assert_eq!(
        parsed.groups[1].matches,
        vec![line(3, "pub fn f() {}", true, false)]
    );
    assert_eq!(parsed.notes.len(), 1);
    assert!(parsed.notes[0].starts_with("— stopped at max_results=3"));
}

#[test]
fn context_rows_attach_to_hyphenated_paths_and_breaks_are_marked() {
    let out = "\
src/my-mod/a-b.rs-9-fn helper() {
src/my-mod/a-b.rs:10:    let x: u32 = 1;
src/my-mod/a-b.rs-11-}
src/my-mod/a-b.rs-40-// far below
src/my-mod/a-b.rs:41:let y = x::z:5:w;
--
src/other.py-1-import os
src/other.py:2:x = os.sep
";
    let parsed = parse_search_matches(out).expect("parses");
    assert!(parsed.notes.is_empty(), "{:?}", parsed.notes);
    assert_eq!(parsed.groups.len(), 2);
    assert_eq!(parsed.groups[0].path, "src/my-mod/a-b.rs");
    assert_eq!(
        parsed.groups[0].matches,
        vec![
            line(9, "fn helper() {", false, false),
            line(10, "    let x: u32 = 1;", true, false),
            line(11, "}", false, false),
            line(40, "// far below", false, true),
            line(41, "let y = x::z:5:w;", true, false),
        ]
    );
    // A `--` before a new file opens no break: the heading already separates them.
    assert_eq!(
        parsed.groups[1].matches,
        vec![
            line(1, "import os", false, false),
            line(2, "x = os.sep", true, false)
        ]
    );
}

#[test]
fn a_context_row_holding_colon_numbers_is_not_a_phantom_file() {
    let out = "src/a.rs-3-x::y:4:z\nsrc/a.rs:4:hit\n";
    let parsed = parse_search_matches(out).expect("parses");
    assert_eq!(parsed.groups.len(), 1);
    assert_eq!(
        parsed.groups[0].matches,
        vec![
            line(3, "x::y:4:z", false, false),
            line(4, "hit", true, false)
        ]
    );
}

#[test]
fn a_daemon_cut_is_a_break_and_a_note() {
    let out = "a.rs:1:one\n\n[... 900 characters truncated ...]\n\na.rs:80:two\n";
    let parsed = parse_search_matches(out).expect("parses");
    assert_eq!(
        parsed.groups[0].matches,
        vec![line(1, "one", true, false), line(80, "two", true, true)]
    );
    assert_eq!(parsed.notes, vec!["[... 900 characters truncated ...]"]);
}

#[test]
fn unknown_formats_fall_back_to_plain_text() {
    assert_eq!(parse_search_matches(""), None);
    assert_eq!(parse_search_matches("src/a.rs\nsrc/b.rs\n"), None);
    assert_eq!(parse_search_matches("no hits"), None);
    // One accidental `x:1:y` among prose is not a search result.
    assert_eq!(
        parse_search_matches("some words here\nmore words\nnote:1:x\n"),
        None
    );
    // A stray row among real hits is kept as a note, not dropped.
    let parsed = parse_search_matches("a.rs:1:x\na.rs:2:y\nleftover\n").expect("parses");
    assert_eq!(parsed.notes, vec!["leftover"]);
}

#[test]
fn rows_are_lexed_by_their_file_language() {
    let parsed =
        parse_search_matches("src/a.rs:1:fn main() {}\nREADME:2:fn main() {}\n").expect("parses");
    let rust = lex_search_group(&parsed.groups[0]);
    assert_eq!(rust.len(), 1);
    assert!(
        rust[0].iter().any(|t| t.kind.is_some()),
        "rust row gets highlight tokens: {:?}",
        rust[0]
    );
    let unknown = lex_search_group(&parsed.groups[1]);
    assert_eq!(unknown, vec![Vec::new()]);
}

#[test]
fn the_lexer_restarts_at_a_break() {
    // Line 2 opens a block comment; line 9 is past a gap and must not inherit it.
    let out = "a.rs-1-x\na.rs:2:/* open\na.rs-8-y\na.rs:9:fn f() {}\n";
    let parsed = parse_search_matches(out).expect("parses");
    let tokens = lex_search_group(&parsed.groups[0]);
    let contiguous = parse_search_matches("a.rs:2:/* open\na.rs-3-fn f() {}\n").expect("parses");
    let continued = lex_search_group(&contiguous.groups[0]);
    assert_ne!(
        tokens[3], continued[1],
        "a row after a break is not lexed as inside the comment"
    );
}
