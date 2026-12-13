use super::*;

const LENIENT: Leniency = Leniency {
    fuzzy: true,
    loose: true,
};
const STRICT: Leniency = Leniency {
    fuzzy: false,
    loose: false,
};

fn literal<'a>(old: &'a str, new: &'a str) -> Replace<'a> {
    Replace {
        old,
        new,
        replace_all: false,
        occurrence: None,
        regex: false,
    }
}

fn regex<'a>(
    old: &'a str,
    new: &'a str,
    replace_all: bool,
    occurrence: Option<usize>,
) -> Replace<'a> {
    Replace {
        old,
        new,
        replace_all,
        occurrence,
        regex: true,
    }
}

fn run(content: &str, r: Replace<'_>) -> Result<String, String> {
    run_with(content, r, LENIENT)
}

fn run_with(content: &str, r: Replace<'_>, leniency: Leniency) -> Result<String, String> {
    let mut text = FileText::parse(content);
    match apply(&mut text, r, leniency, "f.txt") {
        Ok(_) => Ok(text.render()),
        Err(Miss::Refused(why)) => Err(why),
        Err(Miss::NotFound) => Err(not_found(&text, r, "f.txt", false)),
    }
}

#[test]
fn bom_crlf_and_the_final_newline_survive_an_edit() {
    let content = "\u{FEFF}one\r\ntwo\r\nthree\r\n";
    let out = run(content, literal("two\nthree", "2\n3\n4")).unwrap();
    assert_eq!(out, "\u{FEFF}one\r\n2\r\n3\r\n4\r\n");
    // Deleting the last line keeps the file newline-terminated.
    assert_eq!(run("a\nb\n", literal("b\n", "")).unwrap(), "a\n");
    assert_eq!(run("a\nb", literal("b", "c")).unwrap(), "a\nc");
}

#[test]
fn occurrence_picks_one_of_several_and_ambiguity_is_refused() {
    let content = "x = 1\nx = 1\nx = 1\n";
    let pick = |n| Replace {
        occurrence: Some(n),
        ..literal("x = 1", "x = 2")
    };
    assert_eq!(run(content, pick(2)).unwrap(), "x = 1\nx = 2\nx = 1\n");
    let past = run(content, pick(4)).unwrap_err();
    assert!(
        past.contains("occurrence 4 is past the last of the 3"),
        "{past}"
    );
    let ambiguous = run(content, literal("x = 1", "y")).unwrap_err();
    assert!(
        ambiguous.contains("old_string matches 3 places in f.txt, at lines 1, 2, 3"),
        "{ambiguous}"
    );
    let all = Replace {
        replace_all: true,
        ..literal("x = 1", "y")
    };
    assert_eq!(run(content, all).unwrap(), "y\ny\ny\n");
}

#[test]
fn a_lenient_match_names_its_strategy_and_asks_for_the_diff() {
    let mut text = FileText::parse("fn f() {\n        go();\n}\n");
    let done = apply(&mut text, literal("go();\n", "stop();\n"), LENIENT, "f.rs")
        .expect("exact on the substring");
    assert_eq!(done.summary, "1 replacement(s)");
    assert!(!done.show_diff);

    let mut text = FileText::parse("fn f() {\n        if x {\n            go();\n        }\n}\n");
    let done = apply(
        &mut text,
        literal("if x {\n    go();\n}", "if x {\n    stop();\n}"),
        LENIENT,
        "f.rs",
    )
    .expect("indentation");
    assert_eq!(done.summary, "1 replacement(s) by indentation matching");
    assert!(done.show_diff);
    assert!(done.note.is_some());
    assert_eq!(
        text.render(),
        "fn f() {\n        if x {\n            stop();\n        }\n}\n"
    );
}

#[test]
fn strict_matching_takes_exact_and_line_ending_matches_only() {
    let all = |old| Replace {
        replace_all: true,
        ..literal(old, "x")
    };
    assert_eq!(run_with("ab ab\n", all("ab"), STRICT).unwrap(), "x x\n");
    let mut text = FileText::parse("  ab  \n");
    assert!(matches!(
        apply(&mut text, all("ab  \ncd"), STRICT, "f"),
        Err(Miss::NotFound)
    ));
}

#[test]
fn regex_captures_named_groups_occurrence_and_replace_all() {
    let content = "let a = 1;\nlet b = 22;\n";
    assert_eq!(
        run(
            content,
            regex(r"let (\w) = (\d+);", "const ${1}_X: u32 = $2;", true, None)
        )
        .unwrap(),
        "const a_X: u32 = 1;\nconst b_X: u32 = 22;\n"
    );
    assert_eq!(
        run(content, regex(r"(?P<v>\d+);$", "${v}0;", false, Some(2))).unwrap(),
        "let a = 1;\nlet b = 220;\n"
    );
    let ambiguous = run(content, regex(r"\d+", "9", false, None)).unwrap_err();
    assert!(
        ambiguous.contains("pattern matches 2 places"),
        "{ambiguous}"
    );
    let missing = run(content, regex("LET", "x", false, None)).unwrap_err();
    assert!(missing.contains("(?i)"), "{missing}");
    let invalid = run(content, regex("(", "x", false, None)).unwrap_err();
    assert!(invalid.contains("invalid regex"), "{invalid}");
    // `^`/`$` are per line and CRLF-aware; the "line" after the final newline is not one.
    assert_eq!(
        run("a\r\nb\r\n", regex("^", "# ", true, None)).unwrap(),
        "# a\r\n# b\r\n"
    );
}

#[test]
fn sed_style_and_glued_group_references_expand() {
    let content = "fn alpha() {}\n";
    assert_eq!(
        run(content, regex(r"fn (\w+)", r"fn \1_v2", false, None)).unwrap(),
        "fn alpha_v2() {}\n"
    );
    assert_eq!(
        run(content, regex(r"fn (\w+)", "fn $1_v2", false, None)).unwrap(),
        "fn alpha_v2() {}\n"
    );
    assert_eq!(
        run(content, regex(r"fn (?P<n>\w+)", "fn ${n}$$", false, None)).unwrap(),
        "fn alpha$() {}\n"
    );
}

#[test]
fn a_replacement_naming_a_group_the_pattern_lacks_is_refused() {
    let content = "PATH=x\n";
    let err = run(
        content,
        regex("^PATH=.*$", "PATH=\"$HOME/bin:$PATH\"", false, None),
    )
    .unwrap_err();
    assert!(err.contains("`$HOME`"), "{err}");
    assert!(err.contains("$$"), "{err}");
    // `$$` is the literal dollar; `\0` and letters after a backslash stay text.
    assert_eq!(
        run(
            content,
            regex("^PATH=.*$", "PATH=\"$$HOME/bin\"", false, None)
        )
        .unwrap(),
        "PATH=\"$HOME/bin\"\n"
    );
    assert_eq!(
        run("RESET=x\n", regex("=x", "=\"\\033[0m\"", false, None)).unwrap(),
        "RESET=\"\\033[0m\"\n"
    );
    let err = run(content, regex("(P)ATH", "${2}", false, None)).unwrap_err();
    assert!(err.contains("`${2}`"), "{err}");
}

/// `replace_all` under a lenient strategy takes every window that strategy
/// found, each re-indented to its own place, the rest of the file verbatim.
#[test]
fn replace_all_takes_every_indentation_match_each_at_its_own_depth() {
    let content = "fn a() {\n    if x {\n        go();\n    }\n}\nfn b() {\n        if x {\n            go();\n        }\n}\n";
    let mut text = FileText::parse(content);
    let all = Replace {
        replace_all: true,
        ..literal("if x {\n  go();\n}", "if x {\n  stop();\n}")
    };
    let done = apply(&mut text, all, LENIENT, "f.rs").expect("both blocks");
    assert_eq!(done.count, 2);
    assert_eq!(done.summary, "2 replacement(s) by indentation matching");
    assert_eq!(
        text.render(),
        "fn a() {\n    if x {\n        stop();\n    }\n}\nfn b() {\n        if x {\n            stop();\n        }\n}\n"
    );
    // Without replace_all the two are refused, both listed.
    let mut text = FileText::parse(content);
    let one = literal("if x {\n  go();\n}", "if x {\n  stop();\n}");
    let Err(Miss::Refused(why)) = apply(&mut text, one, LENIENT, "f.rs") else {
        panic!("two indentation matches must be refused");
    };
    assert!(
        why.contains("matches 2 places in f.rs (by indentation matching), at lines 2, 7"),
        "{why}"
    );
}

#[test]
fn an_empty_old_string_is_refused() {
    let err = run("a\n", literal("", "x")).unwrap_err();
    assert!(err.contains("cannot be empty"), "{err}");
}
