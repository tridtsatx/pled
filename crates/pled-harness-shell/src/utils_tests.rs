use pled_harness_coreutils::argscan::reads_stdin;

use super::{EnvCall, parse_env, printenv};

fn words(text: &str) -> Vec<String> {
    text.split_whitespace().map(String::from).collect()
}

#[test]
fn a_filter_reads_stdin_only_without_a_file_operand() {
    // (utility, args, reads stdin)
    let table: &[(&str, &str, bool)] = &[
        ("wc", "-l", true),
        ("wc", "-l a.txt", false),
        ("cat", "a.txt - b.txt", true),
        ("grep", "-c foo", true),
        ("grep", "foo a.txt", false),
        ("grep", "-e foo", true),
        ("grep", "-rnefoo", false),
        ("grep", "--regexp=foo in.txt", false),
        ("head", "-n 5", true),
        ("sed", "-n 1,5p", true),
        ("sed", "s/a/b/ in.txt", false),
        ("sed", "-i s/a/b/ in.txt", false),
        ("sed", "-nep in.txt", false),
        ("sort", "-k 2 -t ,", true),
        ("tr", "a-z A-Z", true),
        ("jq", ".name", true),
        ("xargs", "rm -f", true),
        ("tee", "out.txt", true),
        ("od", "-c", true),
        ("od", "-c a.bin", false),
        ("cmp", "- b.txt", true),
        ("cmp", "a.txt b.txt", false),
        ("comm", "-12 a.txt -", true),
        // Never: they take no input, and in `while read f; do rm "$f"; done < list` the
        // loop's input must stay for `read`.
        ("rm", "-f x", false),
        ("ls", "", false),
        ("find", ". -name x", false),
        ("mkdir", "-p d", false),
        ("seq", "3", false),
        ("yes", "", false),
        ("uname", "-a", false),
        ("expr", "1 + 2", false),
        ("chmod", "+x f", false),
    ];
    for &(name, args, expected) in table {
        assert_eq!(reads_stdin(name, &words(args)), expected, "{name} {args}");
    }
}

#[test]
fn env_options_then_assignments_then_the_command() {
    let call = parse_env(&words("-i -u A -uB --unset=C X=1 Y= node -e x=1")).unwrap();
    assert_eq!(
        call,
        EnvCall {
            clear: true,
            unset: words("A B C"),
            set: vec![("X".into(), "1".into()), ("Y".into(), String::new())],
            command: words("node -e x=1"),
        }
    );
    assert_eq!(parse_env(&words("-- -x")).unwrap().command, words("-x"));
    assert!(parse_env(&words("")).unwrap().command.is_empty());
    assert!(parse_env(&words("-u")).is_err());
    assert!(parse_env(&words("-0")).is_err());
    assert!(parse_env(&words("a-b=1 cmd")).is_err());
}

#[test]
fn env_applies_to_the_listing_and_scripts_a_subshell() {
    let vars = vec![
        ("A".to_string(), "1".to_string()),
        ("B".to_string(), "2".to_string()),
    ];
    let call = parse_env(&words("-u A B=3 C=it's")).unwrap();
    assert_eq!(
        call.apply(vars.clone()),
        vec![
            ("B".to_string(), "3".to_string()),
            ("C".to_string(), "it's".to_string())
        ]
    );
    let call = parse_env(&words("-i X=a'b printenv X")).unwrap();
    assert_eq!(
        call.script(&vars),
        r"( unset -v 'A' 'B'; export X='a'\''b'; 'printenv' 'X' )"
    );
}

#[test]
fn printenv_prints_values_and_fails_for_a_missing_name() {
    let vars = vec![
        ("A".to_string(), "1".to_string()),
        ("B".to_string(), "2".to_string()),
    ];
    assert_eq!(printenv(&vars, &[]), ("A=1\nB=2\n".to_string(), 0));
    assert_eq!(printenv(&vars, &words("B A")), ("2\n1\n".to_string(), 0));
    assert_eq!(printenv(&vars, &words("A Z")), ("1\n".to_string(), 1));
}

#[test]
fn head_needs_only_its_count() {
    use std::io::Read as _;

    use super::{Need, head_need, read_input};
    let need = |args: &str| head_need(&words(args));
    assert_eq!(need(""), Need::Lines(10));
    assert_eq!(need("-n 3"), Need::Lines(3));
    assert_eq!(need("-5"), Need::Lines(5));
    assert_eq!(need("-c 16"), Need::Bytes(16));
    assert_eq!(need("--bytes=4 -n2"), Need::Lines(2));
    assert_eq!(need("-n -1"), Need::All);
    assert_eq!(need("-c +2"), Need::Bytes(2));
    assert_eq!(need("-c 1K"), Need::All);

    let endless = std::io::repeat(b'y');
    assert_eq!(read_input(endless, Need::Bytes(3)).unwrap(), b"yyy");
    let lines = std::io::Cursor::new(b"a\nb\nc\n".to_vec()).chain(std::io::repeat(b'z'));
    assert_eq!(read_input(lines, Need::Lines(2)).unwrap(), b"a\nb\n");
    let short = std::io::Cursor::new(b"a\nb".to_vec());
    assert_eq!(read_input(short, Need::Lines(5)).unwrap(), b"a\nb");
}
