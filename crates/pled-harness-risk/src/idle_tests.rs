use super::{ShellIdleKind, classify_shell_idle, classify_shell_idle_on};
use crate::Platform;

#[test]
fn pure_noops_and_comments_classify_as_noop() {
    for cmd in [
        "echo waittestprov",
        "echo w",
        "echo w2",
        "echo",
        "echo \"still waiting?\"",
        "echo \"arr[0]\"",
        "echo '$PATH'",
        "echo 'a*b?'",
        "echo hello >/dev/null",
        "echo hello 2>&1",
        "echo hello 1>&2",
        "echo hello >&-",
        "printf 'waiting\\n'",
        "true",
        "false",
        ":",
        "# just waiting",
        "echo one && echo two; true",
        "echo \"$(echo nested)\"",
        "sh -c 'echo w'",
        "bash -lc 'echo waiting'",
        "env true",
        "command echo ok",
        "builtin true",
        "nice -n 5 echo ok",
        "echo #notcomment",
    ] {
        assert_eq!(classify_shell_idle(cmd), ShellIdleKind::Noop, "{cmd:?}");
    }
}

#[test]
fn dynamic_expansions_redirects_and_real_commands_classify_as_work() {
    for cmd in [
        "",
        "   ",
        "echo $PATH",
        "echo \"$HOME\"",
        "echo ${FOO}",
        "echo $?",
        "echo *.rs",
        "echo file?.txt",
        "echo [ab].txt",
        "echo ~",
        "echo ~/dir",
        "echo $((1 + 1))",
        "echo \"$(echo $FOO)\"",
        "echo \"$(whoami)\"",
        "sleep 1 && echo $(whoami)",
        "echo `whoami`",
        "echo written > marker.txt",
        "echo written >> marker.txt",
        "sleep 3 > out.txt",
        "echo hi | jq .",
        "echo hi < input.txt",
        "FOO=bar echo hi",
        "bash script.sh",
        "sh -c 'cargo test'",
        "time -o timing.txt echo hi",
        "env -S 'echo hi'",
        "command -v cargo",
        "python3 -c 'import time; time.sleep(30)'",
        "node -e 'setTimeout(()=>{}, 1000)' && sleep 1",
        "#!/bin/bash\nsleep 5\ntail -f log",
        "sleep 5 && cargo build",
        "sleep 5\ncargo build",
        "cargo test -- --test-threads=1 && sleep 1",
        "for i in 1 2 3; do curl -s localhost; sleep 1; done",
        "grep -rn sleep src/",
        "cat sleep.txt",
        "ls src/",
        "tail -f build.log",
        "tail --follow=name build.log",
        "date -d '2026-01-01'",
        "date --set='2026-01-01'",
        "date -r file.txt",
        "date -f dates.txt",
        "ping -c 3 example.com",
        "ping 127.0.0.1",
        "read line",
        "read -- -t",
        "echo 'unterminated",
    ] {
        assert_eq!(classify_shell_idle(cmd), ShellIdleKind::Work, "{cmd:?}");
    }
}

#[test]
fn sleeps_and_waits_classify_as_sleep_wait() {
    for cmd in [
        "sleep 2",
        "sleep 60",
        "sleep 10 || true",
        "sleep 30 && tail -5 build.log",
        "sleep 20; ps aux | grep cargo | wc -l",
        "while pgrep -f cargo >/dev/null 2>&1; do sleep 5; done; echo ok",
        "read -t 5",
        "read -rt5 _",
        "read --timeout=2",
        "ping -c 3 127.0.0.1",
        "ping -c3 localhost",
        "ping -c 1 ::1",
        "timeout 0.3 tail -f /dev/null",
        "timeout 1 tail -n 0 -F /dev/null",
        "timeout 1 cat /dev/null",
        "timeout 1 cat",
        "timeout 5 sleep 3",
        "sh -c 'sleep 10'",
    ] {
        assert_eq!(
            classify_shell_idle(cmd),
            ShellIdleKind::SleepWait,
            "{cmd:?}"
        );
    }
}

#[test]
fn status_probes_classify_as_status_watch() {
    for cmd in [
        "ps aux",
        "ps aux | grep cargo | wc -l",
        "pgrep -f cargo",
        "pidof cargo",
        "jobs",
        "date",
        "date +%s",
        "sh -c 'pgrep cargo'",
    ] {
        assert_eq!(
            classify_shell_idle(cmd),
            ShellIdleKind::StatusWatch,
            "{cmd:?}"
        );
    }
}

#[test]
fn windows_wait_and_noop_commands_are_recognized() {
    assert_eq!(
        classify_shell_idle_on(Platform::Windows, "timeout /t 5 /nobreak"),
        ShellIdleKind::SleepWait
    );
    assert_eq!(
        classify_shell_idle_on(Platform::Windows, "Start-Sleep -Seconds 5"),
        ShellIdleKind::SleepWait
    );
    assert_eq!(
        classify_shell_idle_on(Platform::Windows, "ping -n 3 127.0.0.1"),
        ShellIdleKind::SleepWait
    );
    assert_eq!(
        classify_shell_idle_on(Platform::Windows, "ping /n 3 localhost"),
        ShellIdleKind::SleepWait
    );
    assert_eq!(
        classify_shell_idle_on(Platform::Windows, "cmd /c echo w"),
        ShellIdleKind::Noop
    );
    assert_eq!(
        classify_shell_idle_on(Platform::Windows, "rem waiting"),
        ShellIdleKind::Noop
    );
}
