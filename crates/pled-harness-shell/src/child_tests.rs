use super::{Invocation, Source, parse, shebang_shell};

fn words(args: &[&str]) -> Vec<String> {
    args.iter().map(ToString::to_string).collect()
}

fn invocation(source: Source, name: &str, args: &[&str], set: &[&str]) -> Invocation {
    Invocation {
        source,
        name: name.to_string(),
        args: words(args),
        set: words(set),
        shopt_on: Vec::new(),
        shopt_off: Vec::new(),
    }
}

#[test]
fn dash_c_takes_the_command_then_dollar_zero_and_arguments() {
    let got = parse("bash", &words(&["-c", "echo $0 $1", "me", "a", "b"]));
    let want = invocation(Source::Command("echo $0 $1".into()), "me", &["a", "b"], &[]);
    assert_eq!(got, Ok(want));
    let got = parse("sh", &words(&["-c", "true"]));
    assert_eq!(
        got,
        Ok(invocation(Source::Command("true".into()), "sh", &[], &[]))
    );
}

#[test]
fn options_go_to_set_and_shopt() {
    let got = parse(
        "bash",
        &words(&["-euo", "pipefail", "-O", "extglob", "+x", "-lc", "cmd"]),
    )
    .unwrap();
    assert_eq!(got.set, words(&["-eu", "-o", "pipefail", "+x"]));
    assert_eq!(got.shopt_on, words(&["extglob"]));
    assert_eq!(got.source, Source::Command("cmd".into()));
}

#[test]
fn a_file_or_stdin_when_there_is_no_command() {
    let got = parse("bash", &words(&["--norc", "x.sh", "1", "-c"])).unwrap();
    assert_eq!(
        got,
        invocation(Source::File("x.sh".into()), "x.sh", &["1", "-c"], &[])
    );
    let got = parse("bash", &words(&["-s", "a"])).unwrap();
    assert_eq!(got, invocation(Source::Stdin, "bash", &["a"], &[]));
    let got = parse("bash", &[]).unwrap();
    assert_eq!(got, invocation(Source::Stdin, "bash", &[], &[]));
    let got = parse("bash", &words(&["-e", "--", "-x.sh"])).unwrap();
    assert_eq!(got.source, Source::File("-x.sh".into()));
}

#[test]
fn unsupported_invocations_are_refused() {
    for args in [
        &["-i"][..],
        &["-c"],
        &["--rcfile", "x"],
        &["--bogus"],
        &["-o"],
        &["-r", "x"],
    ] {
        assert!(parse("bash", &words(args)).is_err(), "{args:?}");
    }
}

#[test]
fn shebang_lines_naming_a_shell() {
    let table: &[(&str, Option<Option<&str>>)] = &[
        ("#!/bin/bash", Some(None)),
        ("#!/bin/sh", Some(None)),
        ("#! /usr/bin/bash -e", Some(Some("-e"))),
        ("#!/usr/bin/env bash", Some(None)),
        ("#!/usr/bin/env -S bash -eu", Some(Some("-eu"))),
        ("#!/c/Git/bin/bash.exe", Some(None)),
        ("#!/usr/bin/env python3", None),
        ("#!/usr/bin/python3", None),
        ("#!/bin/zsh", None),
        ("echo hi", None),
    ];
    for &(line, want) in table {
        let want = want.map(|o| o.map(str::to_string));
        assert_eq!(shebang_shell(line), want, "{line:?}");
    }
}
