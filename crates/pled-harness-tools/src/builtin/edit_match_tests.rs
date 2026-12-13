use super::*;
use crate::builtin::edit_fuzzy::{IndentMap, unescape};

const ALL: Leniency = Leniency {
    fuzzy: true,
    loose: true,
};

/// Find and splice the way `edit_apply` does, for one unique hit.
fn edit(body: &str, old: &str, new: &str) -> Option<(Strategy, String)> {
    let crlf = body.contains("\r\n");
    let found = find(body, old, &to_lf(new), crlf, ALL).ok()??;
    assert_eq!(
        found.hits.len(),
        1,
        "{:?} matched {:?}",
        found.strategy,
        found.hits
    );
    let hit = &found.hits[0];
    let default_new = to_eol(&to_lf(new), crlf).into_owned();
    let replacement = hit.replacement.clone().unwrap_or(default_new);
    let out = format!(
        "{}{replacement}{}",
        &body[..hit.range.start],
        &body[hit.range.end..]
    );
    Some((found.strategy, out))
}

#[test]
fn each_strategy_finds_what_it_forgives() {
    // (case, file, old_string, new_string, strategy, result)
    let cases: &[(&str, &str, &str, &str, Strategy, &str)] = &[
        (
            "exact",
            "a\nfoo(1)\nb\n",
            "foo(1)",
            "foo(2)",
            Strategy::Exact,
            "a\nfoo(2)\nb\n",
        ),
        (
            "crlf file, lf needle",
            "a\r\nfoo\r\nbar\r\nb\r\n",
            "foo\nbar",
            "foo\nbaz\nqux",
            Strategy::LineEndings,
            "a\r\nfoo\r\nbaz\r\nqux\r\nb\r\n",
        ),
        (
            "trailing blanks in the file",
            "x\nlet a = 1;   \nlet b = 2;\t\ny\n",
            "let a = 1;\nlet b = 2;",
            "let a = 3;\nlet b = 4;",
            Strategy::TrailingWhitespace,
            "x\nlet a = 3;\nlet b = 4;\ny\n",
        ),
        (
            "needle lost its indentation; new is re-indented",
            "fn f() {\n        if x {\n            go();\n        }\n}\n",
            "if x {\n    go();\n}",
            "if y {\n    stop();\n}",
            Strategy::Indentation,
            "fn f() {\n        if y {\n            stop();\n        }\n}\n",
        ),
        (
            "spaces in the needle, tabs in the file",
            "fn f() {\n\tif x {\n\t\tgo();\n\t}\n}\n",
            "    if x {\n        go();\n    }",
            "    if x {\n        go();\n        again();\n    }",
            Strategy::Indentation,
            "fn f() {\n\tif x {\n\t\tgo();\n\t\tagain();\n\t}\n}\n",
        ),
        (
            "two-space needle on a four-space file",
            "impl A {\n    fn f() {\n        g();\n    }\n}\n",
            "fn f() {\n  g();\n}",
            "fn f() {\n  g();\n  h();\n}",
            Strategy::Indentation,
            "impl A {\n    fn f() {\n        g();\n        h();\n    }\n}\n",
        ),
        (
            "smart quotes: the changed line is the model's, the unchanged one the file's",
            "intro\nSay \u{201C}hi\u{201D} \u{2014} then go.\n\u{201C}Stay\u{201D} \u{2014} as is.\nend\n",
            "Say \"hi\" - then go.\n\"Stay\" - as is.",
            "Say \"bye\" - then go.\n\"Stay\" - as is.",
            Strategy::Normalized,
            "intro\nSay \"bye\" - then go.\n\u{201C}Stay\u{201D} \u{2014} as is.\nend\n",
        ),
        (
            "collapsed whitespace runs",
            "let  x   =  1;\n",
            "let x = 1;",
            "let x = 2;",
            Strategy::Normalized,
            "let x = 2;\n",
        ),
        (
            "fragment inside a line with different spacing",
            "    call(a,  b) + rest\n",
            "call(a, b)",
            "call(a, c)",
            Strategy::Fragment,
            "    call(a,  c) + rest\n",
        ),
        (
            "double-escaped needle and replacement",
            "fn f() {\n    println!(\"hi\");\n}\n",
            "    println!(\\\"hi\\\");\\n}",
            "    println!(\\\"bye\\\");\\n}",
            Strategy::Escapes,
            "fn f() {\n    println!(\"bye\");\n}\n",
        ),
    ];
    for (case, file, old, new, strategy, expected) in cases {
        let (got_strategy, out) =
            edit(file, old, new).unwrap_or_else(|| panic!("{case}: no match"));
        assert_eq!(got_strategy, *strategy, "{case}");
        assert_eq!(out, *expected, "{case}");
    }
}

/// Rule: a lenient match rewrites only the lines the model changed; every
/// line it left alone is written back exactly as the file has it.
#[test]
fn lenient_matches_keep_untouched_lines_verbatim() {
    let cases: &[(&str, &str, &str, &str, &str)] = &[
        (
            "markdown hard break on an untouched line",
            "line one  \nline two\nline three\n",
            "line one\nline two",
            "line one\nline 2",
            "line one  \nline 2\nline three\n",
        ),
        (
            "tsv trailing tab on an untouched line",
            "id\tname\t\nx\ty\n",
            "id\tname\nx\ty",
            "id\tname\nx\tz",
            "id\tname\t\nx\tz\n",
        ),
        (
            "typography on an untouched line",
            "intro\nSay \u{201C}hi\u{201D} \u{2014} go.\nKeep \u{201C}this\u{201D}.\nend\n",
            "Say \"hi\" - go.\nKeep \"this\".",
            "Say \"bye\" - go.\nKeep \"this\".",
            "intro\nSay \"bye\" - go.\nKeep \u{201C}this\u{201D}.\nend\n",
        ),
        (
            "a trailing comment kept on an untouched, re-indented block",
            "fn f() {\n    let a = 1;   // keep  \n    let b = 2;\n}\n",
            "let a = 1;   // keep\nlet b = 2;",
            "let a = 1;   // keep\nlet b = 3;",
            "fn f() {\n    let a = 1;   // keep  \n    let b = 3;\n}\n",
        ),
        (
            "typography inside a one-line fragment",
            "say \u{201C}hi\u{201D} \u{2014} then  go\n",
            "\"hi\" - then go",
            "\"hi\" - then stop",
            "say \u{201C}hi\u{201D} \u{2014} then  stop\n",
        ),
    ];
    for (case, file, old, new, expected) in cases {
        let (_, out) = edit(file, old, new).unwrap_or_else(|| panic!("{case}: no match"));
        assert_eq!(out, *expected, "{case}");
    }
}

/// Python/YAML: a needle whose relative indentation differs from the file's
/// is a different structure, not the same block indented differently.
#[test]
fn indentation_that_does_not_map_consistently_is_not_applied() {
    let file = "def f():\n    if a:\n        b()\n    c()\n";
    // c() written at b()'s level: inside the `if` in the needle, outside it in the file.
    assert!(edit(file, "if a:\n    b()\n    c()", "if a:\n    b()\n    d()").is_none());
}

#[test]
fn a_block_matched_only_by_its_anchor_lines_is_never_applied() {
    let file = "fn run() {\n    let a = load();\n    let b = parse(a);\n    store(b);\n}\n";
    let old = "fn run() {\n    let a = load();\n    let b = parse(&a);\n    store(b);\n}";
    assert!(edit(file, old, "fn run() {}").is_none());
}

#[test]
fn escape_repair_never_touches_dollar_backtick_or_single_quote() {
    let file = "echo \"$HOME\"\n";
    let (strategy, out) =
        edit(file, "echo \\\"$HOME\\\"", "echo \\\"\\$HOME/bin\\\"").expect("match");
    assert_eq!(strategy, Strategy::Escapes);
    assert_eq!(out, "echo \"\\$HOME/bin\"\n");
    // A replacement written plainly (raw newline) is used as written.
    let file = "a(\"x\");\nb();\n";
    let (_, out) = edit(file, "a(\\\"x\\\");\\nb();", "a(\"x\\n\");\nb();").expect("match");
    assert_eq!(out, "a(\"x\\n\");\nb();\n");
}

#[test]
fn the_first_strategy_with_any_match_decides_and_reports_every_hit() {
    // Exact finds two: the ambiguity is reported, lenient strategies never run.
    let found = find("ab\nab\n", "ab", "x", false, ALL)
        .unwrap()
        .expect("found");
    assert_eq!(found.strategy, Strategy::Exact);
    assert_eq!(found.hits.len(), 2);
    // Two indentation-only matches stay two (the caller refuses to guess).
    let body = "  go();\n    go();\n";
    let found = find(body, "go();\n", "stop();\n", false, ALL)
        .unwrap()
        .expect("found");
    assert_eq!(found.strategy, Strategy::Exact);
    let found = find(body, "\tgo();", "stop();", false, ALL)
        .unwrap()
        .expect("found");
    assert_eq!(found.strategy, Strategy::Indentation);
    assert_eq!(found.hits.len(), 2);
}

#[test]
fn strict_matching_stops_after_line_endings() {
    let strict = Leniency {
        fuzzy: false,
        loose: false,
    };
    assert!(
        find("  foo  \n", "foo  \nbar", "x", false, strict)
            .unwrap()
            .is_none()
    );
    assert!(
        find("a\r\nb\r\n", "a\nb", "x", true, strict)
            .unwrap()
            .is_some()
    );
}

#[test]
fn a_blank_needle_never_matches_leniently() {
    assert!(
        find("a\n\n\nb\n", " \n \n", "x", false, ALL)
            .unwrap()
            .is_none()
    );
}

#[test]
fn loose_strategies_stay_off_when_the_file_changed_since_it_was_seen() {
    let stale = Leniency {
        fuzzy: true,
        loose: false,
    };
    let body = "let  x =  1;\nsay \u{201C}hi\u{201D}\n";
    assert!(
        find(body, "let x = 1;", "y", false, stale)
            .unwrap()
            .is_none()
    );
    assert!(find(body, "\"hi\"", "y", false, stale).unwrap().is_none());
    assert!(find(body, "let x = 1;", "y", false, ALL).unwrap().is_some());
}

#[test]
fn an_inconsistent_indentation_reports_every_line_s_columns() {
    let file = "def f():\n    if a:\n        b()\n    c()\n";
    let mismatch = find(file, "if a:\n    b()\n    c()", "x", false, ALL).unwrap_err();
    assert_eq!(mismatch.rows, [(2, 4, 0), (3, 8, 4), (4, 4, 4)]);
}

#[test]
fn indentation_maps_depth_and_style_or_refuses() {
    let identity = IndentMap::new(&["  x"], &["  x"]).expect("consistent");
    assert_eq!(identity.apply("    a"), "    a");
    let tabs = IndentMap::new(&["x", "  y"], &["\tx", "\t\ty"]).expect("consistent");
    let lines: Vec<String> = "a\n  b\n\nc"
        .split('\n')
        .map(|l| tabs.apply(l).into_owned())
        .collect();
    assert_eq!(lines, ["\ta", "\t\tb", "", "\tc"]);
    // One level deeper in the needle, two levels deeper in the file: no map.
    assert!(IndentMap::new(&["x", "  y", "  z"], &["x", "  y", "    z"]).is_none());
}

#[test]
fn line_map_covers_crlf_and_an_unterminated_last_line() {
    let body = "a\r\nbb\nc";
    let lines = line_map(body);
    let texts: Vec<&str> = lines.iter().map(|l| &body[l.start..l.end]).collect();
    assert_eq!(texts, ["a", "bb", "c"]);
    assert_eq!(lines[0].next, 3);
    assert_eq!(lines[2].next, body.len());
}

#[test]
fn unescape_handles_the_common_sequences_and_keeps_unknown_ones() {
    assert_eq!(unescape(r#"a\nb\t\"c\" \\ \d"#), "a\nb\t\"c\" \\ \\d");
    assert!(matches!(unescape("plain"), Cow::Borrowed(_)));
}
