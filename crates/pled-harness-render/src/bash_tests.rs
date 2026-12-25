use super::*;

#[test]
fn test_tokenize_simple_command_and_flags() {
    let input = "ls -la /tmp";
    let spans = tokenize(input);
    assert_eq!(
        spans,
        vec![
            BashSpan {
                text: "ls",
                role: BashRole::Command
            },
            BashSpan {
                text: " ",
                role: BashRole::Argument
            },
            BashSpan {
                text: "-la",
                role: BashRole::Flag
            },
            BashSpan {
                text: " ",
                role: BashRole::Argument
            },
            BashSpan {
                text: "/tmp",
                role: BashRole::Argument
            },
        ]
    );
    let reconstructed: String = spans.iter().map(|s| s.text).collect();
    assert_eq!(reconstructed, input);
}

#[test]
fn test_tokenize_pipes_and_command_chains() {
    let input = "cat file.txt | grep error && echo done || exit 1 ; rm tmp";
    let spans = tokenize(input);
    let commands: Vec<&str> = spans
        .iter()
        .filter(|s| s.role == BashRole::Command)
        .map(|s| s.text)
        .collect();
    assert_eq!(commands, vec!["cat", "grep", "echo", "exit", "rm"]);

    let operators: Vec<&str> = spans
        .iter()
        .filter(|s| s.role == BashRole::Operator)
        .map(|s| s.text)
        .collect();
    assert_eq!(operators, vec!["|", "&&", "||", ";"]);

    let reconstructed: String = spans.iter().map(|s| s.text).collect();
    assert_eq!(reconstructed, input);
}

#[test]
fn test_tokenize_quoted_strings_single_and_double() {
    let input = "echo 'single quote' \"double quote\"";
    let spans = tokenize(input);
    let strings: Vec<&str> = spans
        .iter()
        .filter(|s| s.role == BashRole::String)
        .map(|s| s.text)
        .collect();
    assert_eq!(strings, vec!["'single quote'", "\"double quote\""]);

    let reconstructed: String = spans.iter().map(|s| s.text).collect();
    assert_eq!(reconstructed, input);
}

#[test]
fn test_tokenize_unterminated_quote_to_end_of_line() {
    let input = "echo \"unterminated string";
    let spans = tokenize(input);
    assert_eq!(
        spans,
        vec![
            BashSpan {
                text: "echo",
                role: BashRole::Command
            },
            BashSpan {
                text: " ",
                role: BashRole::Argument
            },
            BashSpan {
                text: "\"unterminated string",
                role: BashRole::String
            },
        ]
    );

    let single_unterminated = "git commit -m 'half string";
    let spans2 = tokenize(single_unterminated);
    assert_eq!(
        spans2.last(),
        Some(&BashSpan {
            text: "'half string",
            role: BashRole::String
        })
    );
}

#[test]
fn test_tokenize_variables() {
    let input = "echo $USER ${HOME} $? $$";
    let spans = tokenize(input);
    let vars: Vec<&str> = spans
        .iter()
        .filter(|s| s.role == BashRole::Variable)
        .map(|s| s.text)
        .collect();
    assert_eq!(vars, vec!["$USER", "${HOME}", "$?", "$$"]);

    let reconstructed: String = spans.iter().map(|s| s.text).collect();
    assert_eq!(reconstructed, input);
}

#[test]
fn test_tokenize_redirections() {
    let input = "cmd < input.txt > output.txt >> append.log 2>&1 &";
    let spans = tokenize(input);
    let ops: Vec<&str> = spans
        .iter()
        .filter(|s| s.role == BashRole::Operator)
        .map(|s| s.text)
        .collect();
    assert_eq!(ops, vec!["<", ">", ">>", "2>&1", "&"]);

    let reconstructed: String = spans.iter().map(|s| s.text).collect();
    assert_eq!(reconstructed, input);
}

/// Every input must be reconstructible byte-for-byte from non-empty spans. An
/// empty span means the scanner stood still on that byte — the shape that made
/// `$(` spin the tokenizer until it exhausted RAM.
fn assert_progress(input: &str) {
    let spans = tokenize(input);
    assert!(
        spans.iter().all(|s| !s.text.is_empty()),
        "empty span in {input:?}: {spans:?}"
    );
    let reconstructed: String = spans.iter().map(|s| s.text).collect();
    assert_eq!(reconstructed, input);
}

#[test]
fn test_tokenize_command_substitution_terminates() {
    // The real transcript line that grew the span vector past 3 GiB on redraw.
    assert_progress(
        "GIT_DIR=$(cd \"$(git rev-parse --git-dir)\" 2>/dev/null && pwd -P); \
         echo \"GIT_DIR=$GIT_DIR\"",
    );
    assert_progress("echo $(date)");
    assert_progress("$(cmd)");
    assert_progress("a=$(b $(c))");
}

#[test]
fn test_tokenize_bare_dollar_terminates() {
    assert_progress("echo $");
    assert_progress("$");
    assert_progress("echo $ $ $");
    assert_progress("cost is 5$ total");
    assert_progress("echo $-flag");
}

#[test]
fn test_tokenize_parens_are_operators() {
    assert_progress("(cd /tmp && ls)");
    let spans = tokenize("echo $(git status)");
    // The command inside the substitution is highlighted as a command, not as an
    // argument of `echo`.
    let commands: Vec<&str> = spans
        .iter()
        .filter(|s| s.role == BashRole::Command)
        .map(|s| s.text)
        .collect();
    assert_eq!(commands, vec!["echo", "git"]);
    let opener = spans.iter().find(|s| s.text == "$(").expect("$( span");
    assert_eq!(opener.role, BashRole::Variable);
}

fn parts(input: &str) -> (Option<String>, Vec<(&str, &str)>, &str) {
    let p = split_command(input);
    (
        p.cd,
        p.env.iter().map(|e| (e.name, e.value)).collect(),
        p.command,
    )
}

#[test]
fn a_leading_cd_is_lifted_off_with_quotes_resolved() {
    assert_eq!(
        parts("cd /tmp/work && cargo test"),
        (Some("/tmp/work".into()), vec![], "cargo test")
    );
    assert_eq!(
        parts("cd \"my dir\" && ls"),
        (Some("my dir".into()), vec![], "ls")
    );
    assert_eq!(
        parts("cd 'it s' &&   ls -la"),
        (Some("it s".into()), vec![], "ls -la")
    );
    assert_eq!(
        parts("cd a\\ b && make"),
        (Some("a b".into()), vec![], "make")
    );
    assert_eq!(parts("cd\t/x &&\nls"), (Some("/x".into()), vec![], "ls"));
}

#[test]
fn cd_is_left_to_the_shell_when_it_is_more_than_a_bare_cd_and() {
    for input in [
        "cd /tmp 2>/dev/null && ls",
        "cd a b && ls",
        "cd $HOME && ls",
        "cd `pwd` && ls",
        "cd /x || ls",
        "cd /x; ls",
        "cd /x | cat",
        "cd /x & ls",
        "cd \"unterminated && ls",
        "cd 'x",
        "cd",
        "cd ",
        "cdx /y && ls",
        "cd a\\\nb && ls",
        "cd 'a\nb' && ls",
        "cd \"a\nb\" && ls",
        "cd \"a\rb\" && ls",
        "echo cd /x && ls",
        "cd /x",
    ] {
        let p = split_command(input);
        assert_eq!(p.cd, None, "{input:?}");
        assert_eq!(p.command, input, "{input:?}");
        assert_eq!(p.command_start, 0);
    }
}

#[test]
fn env_assignments_before_the_program_are_listed() {
    assert_eq!(
        parts("RUST_LOG=debug cargo run"),
        (None, vec![("RUST_LOG", "debug")], "cargo run")
    );
    assert_eq!(
        parts("A=1 B=\"two words\" C='x y' make -j4"),
        (
            None,
            vec![("A", "1"), ("B", "\"two words\""), ("C", "'x y'")],
            "make -j4"
        )
    );
    assert_eq!(
        parts("cd /srv && FOO=bar ./run.sh"),
        (Some("/srv".into()), vec![("FOO", "bar")], "./run.sh")
    );
}

#[test]
fn assignment_shaped_arguments_and_bare_assignments_stay_in_the_command() {
    for input in [
        "echo A=1",
        "A=1",
        "A=1 ",
        "A=\"open",
        "1A=2 ls",
        "=x ls",
        "A= ",
        "FOO='a\nb' ls",
        "FOO=\"a\nb\" ls",
        "FOO=\"a\rb\" ls",
        "FOO=a\\\nb ls",
        "FOO=\"a\\\nb\" ls",
    ] {
        let p = split_command(input);
        assert!(p.env.is_empty(), "{input:?}");
        assert_eq!(p.command, input, "{input:?}");
    }
    // An empty value is still an assignment when a program follows.
    assert_eq!(parts("A= ls"), (None, vec![("A", "")], "ls"));
}

#[test]
fn every_prefix_of_a_streaming_command_splits_without_panicking() {
    let full = "cd /tmp/x && FOO=1 BAR=\"a b\" cargo test -p é -- --nocapture # ünï";
    for end in (0..=full.len()).filter(|i| full.is_char_boundary(*i)) {
        let prefix = &full[..end];
        let p = split_command(prefix);
        assert_eq!(p.command, &prefix[p.command_start..], "{prefix:?}");
        // What was lifted off is only ever the complete structure.
        if let Some(cd) = &p.cd {
            assert_eq!(cd, "/tmp/x", "{prefix:?}");
            assert!(prefix.contains("&&"), "{prefix:?}");
        }
        for env in &p.env {
            assert!(matches!(env.name, "FOO" | "BAR"), "{prefix:?}");
        }
    }
    let p = split_command(full);
    assert_eq!(p.cd.as_deref(), Some("/tmp/x"));
    assert_eq!(p.env.len(), 2);
    assert_eq!(p.command, "cargo test -p é -- --nocapture # ünï");
}

#[test]
fn span_offsets_locate_each_span_in_the_line() {
    let line = "git commit -m \"a b\" && echo $HOME";
    let spans = tokenize(line);
    for span in &spans {
        let start = span_start(line, span);
        assert_eq!(&line[start..start + span.text.len()], span.text);
    }
}
