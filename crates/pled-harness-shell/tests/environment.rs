//! The shell environment scripts expect (WP4 of the rush-p design), through the library on
//! any OS: child shells, `xargs`/`find -exec` running any command, `timeout`, `ulimit`,
//! `LANG`, bounded `head`. Windows-only paths and devices are in `windows.rs`.

use std::io::{Read, Seek};
use std::path::Path;
use std::time::{Duration, Instant};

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
        text.replace("\r\n", "\n")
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

fn ok(command: &str, expected: &str) {
    let out = sh(command);
    assert_eq!(
        (out.code, out.stdout.as_str()),
        (0, expected),
        "command: {command}\nstderr: {}",
        out.stderr
    );
}

#[test]
fn bash_c_runs_a_child_shell_with_dollar_zero_arguments_and_status() {
    ok(
        "bash -c 'echo \"$0 $1 $2\"; exit 3' me a b; echo rc=$?",
        "me a b\nrc=3\n",
    );
    ok("sh -c 'echo $0'; bash -c 'echo $0'", "sh\nbash\n");
    ok("bash -c 'exit 7'; echo $?", "7\n");
}

#[test]
fn a_child_shell_gets_exports_and_the_directory_only() {
    ok(
        "export X=1; Y=2; f() { :; }; set -e; shopt -s extglob; mkdir d; cd d; \
         bash -c 'echo \"$X-$Y\"; type f >/dev/null 2>&1 || echo nofunc; \
         [[ $- == *e* ]] || echo noerrexit; basename \"$PWD\"'",
        "1-\nnofunc\nnoerrexit\nd\n",
    );
    ok(
        "FOO=tmp bash -c 'echo $FOO'; echo \"[${FOO-}]\"",
        "tmp\n[]\n",
    );
    ok(
        "bash -c 'X=9; cd /'; echo \"[${X-}]\"; basename \"$PWD\" | grep -c .",
        "[]\n1\n",
    );
}

#[test]
fn bash_runs_script_files_and_stdin() {
    ok(
        "printf 'echo \"$0:$1:$#\"\\nexit 4\\n' > s.sh; bash s.sh x y; echo $?; sh ./s.sh; echo end",
        "s.sh:x:2\n4\n./s.sh::0\nend\n",
    );
    ok("echo 'echo piped $1' | bash -s z", "piped z\n");
    ok("bash <<'EOF'\necho heredoc\nEOF", "heredoc\n");
}

#[test]
fn bash_options_apply_before_the_script() {
    ok(
        "bash -euo pipefail -c 'false | true; echo not reached'; echo $?",
        "1\n",
    );
    ok("bash -O extglob -c 'shopt -q extglob && echo on'", "on\n");
    ok("bash -lc 'echo login'", "login\n");
    let out = sh("bash -i -c true");
    assert_eq!(out.code, 2, "{}", out.stderr);
    assert!(out.stderr.contains("interactive"), "{}", out.stderr);
}

#[test]
fn xargs_runs_functions_builtins_and_programs() {
    ok(
        "f() { echo \"f:$1\"; }; printf 'a\\nb\\n' | xargs -n1 f",
        "f:a\nf:b\n",
    );
    ok("printf 'a b\\n' | xargs -I{} echo '<{}>'", "<a b>\n");
    ok("printf '1 2 3' | xargs -n2 bash -c 'echo $#' x", "2\n1\n");
    ok("printf 'x\\n' | xargs false; echo $?", "123\n");
    ok(
        "printf 'x\\n' | xargs nosuchcommand-wp4 2>/dev/null; echo $?",
        "127\n",
    );
    // The runs read nothing of xargs' input.
    ok(
        "printf 'a\\nb\\n' | xargs -n1 sh -c 'cat; echo \"$1\"' x",
        "a\nb\n",
    );
    // Nothing a run changes reaches the caller.
    ok(
        "printf 'a\\n' | xargs -I{} export LEAK={}; echo \"[${LEAK-}]\"",
        "[]\n",
    );
}

#[test]
fn find_exec_runs_any_command() {
    let setup = "mkdir -p d/e; touch d/a.txt d/e/b.txt d/c.log; ";
    ok(
        &format!("{setup} g() {{ echo \"g:$1\"; }}; find d -name '*.txt' -exec g {{}} \\; | sort"),
        "g:d/a.txt\ng:d/e/b.txt\n",
    );
    ok(
        &format!("{setup} find d -name '*.txt' -exec echo {{}} + | tr ' ' '\\n' | sort"),
        "d/a.txt\nd/e/b.txt\n",
    );
    ok(
        &format!(
            "{setup} find d -name b.txt -execdir sh -c 'basename \"$PWD\"; echo $1' x {{}} \\;"
        ),
        "e\n./b.txt\n",
    );
    ok(
        &format!("{setup} find d -name '*.log' -exec rm {{}} \\; ; ls d | sort"),
        "a.txt\ne\n",
    );
    ok(
        &format!("{setup} find d -path d/e -prune -o -name '*.txt' -exec echo {{}} \\;"),
        "d/a.txt\n",
    );
    // A failing `+` run makes find fail; a failing `;` run is only a false test.
    ok(
        &format!("{setup} find d -name '*.txt' -exec false {{}} +; echo $?"),
        "1\n",
    );
    ok(
        &format!("{setup} find d -name '*.txt' -exec false {{}} \\; ; echo $?"),
        "0\n",
    );
    // -ok asks on stderr; with no `y` on input nothing runs.
    ok(
        &format!("{setup} find d -name a.txt -ok rm {{}} \\; ; ls d | sort"),
        "a.txt\nc.log\ne\n",
    );
    let out = sh("mkdir d; find d -exec true {} \\; -print");
    assert_eq!(out.code, 1, "{}", out.stderr);
    assert!(
        out.stderr.contains("last part of the expression"),
        "{}",
        out.stderr
    );
}

#[test]
fn awk_commands_use_the_streams_awk_was_given() {
    // Into a pipeline stage, a redirection, and from the stage's standard input.
    ok(
        "awk 'BEGIN{system(\"echo from-system\"); print \"x\" | \"cat\"}' | tr a-z A-Z",
        "FROM-SYSTEM\nX\n",
    );
    ok("echo in | awk '{print | \"tr a-z A-Z\"}'", "IN\n");
    ok(
        "awk 'BEGIN{print \"x\" | \"cat\"; close(\"cat\"); system(\"echo y\")}' > f; cat f",
        "x\ny\n",
    );
    // The command is `sh -c`: it sees the exported variables, not functions or plain variables.
    ok(
        "export A=1; B=2; f() { :; }; awk 'BEGIN{system(\"echo [$A][$B]; type f >/dev/null 2>&1 || echo nofunc\")}'",
        "[1][]\nnofunc\n",
    );
}

#[test]
fn a_timeout_does_not_wait_for_a_command_awk_started() {
    let started = Instant::now();
    ok(
        "timeout 0.2 awk 'BEGIN{system(\"sleep 3\"); print \"late\"}'; echo $?",
        "124\n",
    );
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn timeout_ends_the_command_with_gnu_statuses() {
    let started = Instant::now();
    ok("timeout 0.2 sleep 5; echo $?", "124\n");
    ok("f() { sleep 5; }; timeout 0.2 f; echo $?", "124\n");
    ok("timeout -s KILL 0.2 sleep 5; echo $?", "137\n");
    ok("timeout --preserve-status 0.2 sleep 5; echo $?", "143\n");
    ok("timeout 0.2 yes > out; echo $?", "124\n");
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "{:?}",
        started.elapsed()
    );
    ok("timeout 5 true; echo $?", "0\n");
    ok("timeout 5 bash -c 'exit 3'; echo $?", "3\n");
    ok("timeout 0 bash -c 'echo no limit'", "no limit\n");
    ok("timeout 1 nosuchcommand-wp4 2>/dev/null; echo $?", "127\n");
    let out = sh("timeout 0.2 sleep 5");
    assert_eq!(out.code, 124);
    let out = sh("timeout -v 0.1 sleep 5");
    assert!(
        out.stderr
            .contains("timeout: sending signal TERM to command 'sleep'"),
        "{}",
        out.stderr
    );
    let out = sh("timeout x sleep 1");
    assert_eq!(out.code, 125, "{}", out.stderr);
}

#[cfg(unix)]
#[test]
fn timeout_kills_a_program() {
    let started = Instant::now();
    ok("timeout 0.3 /bin/sleep 5; echo $?", "124\n");
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn ulimit_and_umask_answer() {
    ok(
        "ulimit; ulimit -n; ulimit -n unlimited && echo set",
        "unlimited\nunlimited\nset\n",
    );
    let out = sh("ulimit -n 4096");
    assert_eq!(out.code, 1);
    assert!(
        out.stderr.contains("open files: cannot modify limit"),
        "{}",
        out.stderr
    );
}

#[test]
fn lang_defaults_to_c_utf8() {
    ok("env -u LANG bash -c 'echo \"$LANG\"'", "C.UTF-8\n");
    ok("LANG=de_DE.UTF-8 bash -c 'echo \"$LANG\"'", "de_DE.UTF-8\n");
}

#[test]
fn head_reads_only_what_it_needs() {
    ok("yes | head -n 3", "y\ny\ny\n");
    ok("yes abc | head -c 7; echo", "abc\nabc\n");
    ok("echo hi | cat /dev/stdin", "hi\n");
    ok("sleep 0.01s; sleep 0.001m; echo slept", "slept\n");
}

#[test]
fn printf_errors_are_the_shells() {
    let out = sh("printf '%d\\n' x; echo rc=$?");
    assert_eq!(out.stdout, "0\nrc=1\n");
    assert!(out.stderr.contains("x: invalid number"), "{}", out.stderr);
    assert!(
        !out.stderr.contains(".exe") && !out.stderr.contains("environment-"),
        "{}",
        out.stderr
    );
}

#[test]
fn utilities_get_the_commands_environment_and_input() {
    ok(
        "X=val awk 'BEGIN{print ENVIRON[\"X\"]}'; echo \"[${X-}]\"",
        "val\n[]\n",
    );
    ok(
        "TZ=UTC touch -t 200001020304 f; TZ=UTC stat -c %Y f",
        "946782240\n",
    );
    ok(
        "printf 'a b\\n' | awk '{print $2}'; awk '{print $1}' <<< 'x y'",
        "b\nx\n",
    );
    ok(
        "export PATH=\"$PWD/bin:$PATH\"; mkdir bin; which -a nosuch-wp4 || echo none",
        "none\n",
    );
}

#[test]
fn bash_c_runs_the_lines_before_a_syntax_error() {
    let out = sh("bash -c $'echo before\\nif then fi\\necho after'; echo \"rc=$?\"");
    assert_eq!(out.stdout, "before\nrc=2\n", "{}", out.stderr);
    assert!(out.stderr.contains("syntax error"), "{}", out.stderr);
}

#[test]
fn hash_reports_an_empty_table() {
    ok("hash; echo rc=$?", "hash: hash table empty\nrc=0\n");
}
