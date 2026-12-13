//! The script set of the Windows port inventory (§3), through the library on any OS.
//! Each command runs in its own temporary directory with its own streams.

use std::io::{Read, Seek};
use std::path::Path;

use pled_harness_shell::{Streams, run_in};

struct Out {
    code: u8,
    stdout: String,
    stderr: String,
}

fn sh_in(dir: &Path, command: &str) -> Out {
    let mut stdout = tempfile::tempfile().unwrap();
    let mut stderr = tempfile::tempfile().unwrap();
    let streams = Streams {
        stdin: Some(tempfile::tempfile().unwrap()),
        stdout: Some(stdout.try_clone().unwrap()),
        stderr: Some(stderr.try_clone().unwrap()),
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let code = runtime.block_on(run_in(command, dir, streams)).unwrap();
    runtime.shutdown_background();
    let read = |file: &mut std::fs::File| {
        let mut text = String::new();
        file.rewind().unwrap();
        file.read_to_string(&mut text).unwrap();
        text
    };
    Out {
        code,
        stdout: read(&mut stdout),
        stderr: read(&mut stderr),
    }
}

fn sh(command: &str) -> Out {
    let dir = tempfile::tempdir().unwrap();
    sh_in(dir.path(), command)
}

/// `command` must exit 0 and print exactly `expected` (line endings normalised: Windows
/// programs print CRLF).
fn ok(command: &str, expected: &str) {
    let out = sh(command);
    assert_eq!(
        (out.code, out.stdout.replace("\r\n", "\n").as_str()),
        (0, expected),
        "command: {command}\nstderr: {}",
        out.stderr
    );
}

/// A program (not a builtin) that prints the environment variable `name`.
fn external_echo_var(name: &str) -> String {
    if cfg!(windows) {
        format!("cmd /c echo %{name}%")
    } else {
        format!("sh -c 'echo ${name}'")
    }
}

fn external_exit(code: u8) -> String {
    if cfg!(windows) {
        format!("cmd /c \"exit {code}\"")
    } else {
        format!("sh -c 'exit {code}'")
    }
}

#[test]
fn and_or_lists() {
    ok(
        "true && echo yes || echo no; false && echo bad || echo fallback",
        "yes\nfallback\n",
    );
}

#[test]
fn pipes_of_builtins_and_utilities() {
    ok("printf 'b\\na\\nc\\n' | sort | head -n 2", "a\nb\n");
    ok("echo hello | tr a-z A-Z | rev", "OLLEH\n");
}

#[test]
fn redirections_between_streams() {
    let out = sh("ls no-such-file 2>&1 | wc -l");
    assert_eq!((out.code, out.stdout.trim()), (0, "1"), "{}", out.stderr);
    let out = sh("echo err >&2; echo out");
    assert_eq!(
        (out.stdout.as_str(), out.stderr.as_str()),
        ("out\n", "err\n")
    );
    ok("echo hi > /dev/null; echo ok", "ok\n");
}

#[test]
fn subshells_keep_their_changes() {
    ok(
        "mkdir sub && (cd sub && basename \"$PWD\") && basename \"$(cd sub && pwd)\" && \
         (echo a; echo b) > out.txt && cat out.txt && x=1 && (x=2) && echo $x",
        "sub\nsub\na\nb\n1\n",
    );
}

#[test]
fn command_substitution() {
    ok(
        "x=$(echo hi | tr a-z A-Z); echo \"$x\" `echo there`",
        "HI there\n",
    );
}

#[test]
fn heredocs_expand_unless_quoted() {
    ok(
        "X=v; cat <<EOF\nline $X\nEOF\ncat <<'EOF'\n$X\nEOF",
        "line v\n$X\n",
    );
}

#[test]
fn cd_and_relative_paths() {
    ok(
        "mkdir -p a/b && cd a && touch b/f.txt && ls b && cd .. && ls a/b && cd a/b && \
         cd ../.. && ls",
        "f.txt\nf.txt\na\n",
    );
}

#[test]
fn assignments_reach_builtins_and_programs() {
    ok(
        &format!("VAR=x printenv VAR; VAR=y {}", external_echo_var("VAR")),
        "x\ny\n",
    );
    ok(
        &format!(
            "export A=1; printenv A; env | grep '^A='; env A=2 {}; env -u A printenv A; echo $?",
            external_echo_var("A")
        ),
        "1\nA=1\n2\n1\n",
    );
}

#[test]
fn set_e_stops_at_the_first_failure() {
    let out = sh("set -e; false; echo unreachable");
    assert_eq!((out.code, out.stdout.as_str()), (1, ""));
}

#[test]
fn exit_trap_runs_last() {
    ok("trap 'echo bye' EXIT; echo hi", "hi\nbye\n");
}

#[test]
fn exit_codes() {
    assert_eq!(sh("exit 3").code, 3);
    ok("(exit 4); echo $?", "4\n");
    assert_eq!(sh(&external_exit(5)).code, 5);
    let out = sh("no-such-command-pled");
    assert_eq!(out.code, 127);
    assert_eq!(
        out.stderr,
        "bash: line 1: no-such-command-pled: command not found\n"
    );
}

#[test]
fn errors_are_plain_text() {
    let out = sh("cd no-such-dir; ls no-such-file; no-such-command-pled");
    assert!(!out.stderr.contains('\u{1b}'), "{:?}", out.stderr);
    assert!(out.stderr.contains("no-such-file"), "{:?}", out.stderr);
}

#[test]
fn arrays_and_loops() {
    ok(
        "a=(x y z); echo ${#a[@]} ${a[1]}; for i in \"${a[@]}\"; do printf '%s,' \"$i\"; done; echo",
        "3 y\nx,y,z,\n",
    );
    ok(
        "printf '1\\n2\\n3\\n' | while read n; do if [ \"$n\" -gt 1 ]; then echo \"n=$n\"; fi; done",
        "n=2\nn=3\n",
    );
}

#[test]
fn parameter_and_arithmetic_expansion() {
    ok(
        "s=hello; echo ${s^^} ${s:1:3} ${s%lo} ${s#he} ${missing:-def} $((2*21)) $'a\\tb'",
        "HELLO ell hel llo def 42 a\tb\n",
    );
}

#[test]
fn utilities_in_pipelines() {
    ok(
        "printf 'a.rs\\nb.txt\\nc.rs\\n' > list && cat list | grep '\\.rs$' | wc -l | tr -d ' '",
        "2\n",
    );
    ok(
        "mkdir -p d/e && touch d/x.rs d/e/y.rs d/z.txt && find d -name '*.rs' | sort && \
         ls d | grep rs | wc -l | tr -d ' '",
        "d/e/y.rs\nd/x.rs\n1\n",
    );
    ok("echo 'a b' | sed 's/a/c/'", "c b\n");
    ok(
        "touch f1 f2 && ls | xargs rm && ls | wc -l | tr -d ' '",
        "0\n",
    );
    ok("mkdir -p t/u && touch t/u/v && rm -rf t && ls", "");
}

#[test]
fn a_loop_body_utility_does_not_eat_the_loop_input() {
    ok(
        "printf 'f1\\nf2\\n' > list && touch f1 f2 && while read f; do rm \"$f\"; done < list && ls",
        "list\n",
    );
}

#[test]
fn nine_thousand_bytes_through_a_pipe() {
    ok(
        "printf '%9000s' x | wc -c | tr -d ' '; x=$(printf '%9000s' x); echo ${#x}; \
         printf '%9000s' x > big; cat big | cat | wc -c | tr -d ' '",
        "9000\n9000\n9000\n",
    );
}

/// More than a Windows pipe buffer (4 KiB) from a function into a `while read` loop: upstream
/// brush#1359 hung here on Windows.
#[test]
fn function_into_read_loop_past_a_pipe_buffer() {
    ok(
        "repeat() { until [ $1 -le 0 ]; do printf %s \"$2\"; set -- $(($1-1)) \"$2\"; done; }; \
         repeat 300 $'123456789012345\\n' | while IFS= read -r x; do printf '%s\\n' \"$x\"; done \
         | wc -l | tr -d ' '",
        "300\n",
    );
}
