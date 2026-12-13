//! Windows-only behaviour: `PATHEXT` programs, MSYS drive paths, Ctrl-Break reaching the
//! worker and its children, and `kill` of programs. The worker and its child are this test
//! binary itself, re-run with `ROLE` set (see [`role`]).

#![cfg(windows)]

use std::io::{Read, Seek};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use pled_harness_shell::{Streams, run_in};

const ROLE: &str = "PLED_SHELL_TEST_ROLE";
const COMMAND: &str = "PLED_SHELL_TEST_COMMAND";
const PID_FILE: &str = "PLED_SHELL_TEST_PID_FILE";

fn sh_in(dir: &Path, command: &str) -> (u8, String, String) {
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
    (code, read(&mut stdout), read(&mut stderr))
}

#[test]
fn cmd_and_bat_programs_resolve_through_pathext() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    // `npx` ships as a shell script beside `npx.cmd`: the script cannot be started.
    std::fs::write(bin.join("tool"), "#!/bin/sh\necho script\n").unwrap();
    std::fs::write(bin.join("tool.cmd"), "@echo tool %1\r\n").unwrap();
    std::fs::write(bin.join("b.bat"), "@echo bat %~1\r\n").unwrap();
    let (code, out, err) = sh_in(
        dir.path(),
        "export PATH=\"$PWD\\bin;$PATH\"; tool one && b 'two words' && ./bin/tool three && \
         cd bin && ./tool four && tool.cmd five",
    );
    assert_eq!(
        (code, out.as_str()),
        (
            0,
            "tool one\nbat two words\ntool three\ntool four\ntool five\n"
        ),
        "{err}"
    );
}

#[test]
fn msys_drive_paths_work_for_cd_utilities_and_programs() {
    let dir = tempfile::tempdir().unwrap();
    let (code, out, err) = sh_in(
        dir.path(),
        "cd /c/ && pwd && cd /c && pwd && ls /c/Windows | grep -i '^system32$' && \
         cmd /c dir /b /c/Windows/System32/drivers/etc | grep -i '^hosts$' && \
         test -x \"$SystemRoot/System32/cmd.exe\" && echo exe",
    );
    assert_eq!(
        (code, out.to_lowercase().as_str()),
        (0, "c:\\\nc:\\\nsystem32\nhosts\nexe\n"),
        "{err}"
    );
}

#[test]
fn tmp_is_the_temporary_directory_for_the_shell_builtins_and_programs() {
    let dir = tempfile::tempdir().unwrap();
    let name = format!("pled-wp4-{}", std::process::id());
    let (code, out, err) = sh_in(
        dir.path(),
        &format!(
            "echo hi > /tmp/{name} && cat /tmp/{name} && [ -f /tmp/{name} ] && echo test && \
             read -r line < /tmp/{name} && echo \"read $line\" && \
             findstr hi /tmp/{name} && cmd /c type \"--x=/tmp/{name}\" 2>&1 | grep -c x= ; \
             (cd /tmp && [ -f {name} ] && echo cd) && rm /tmp/{name} && \
             [ ! -e /tmp/{name} ] && echo gone"
        ),
    );
    assert_eq!(
        (code, out.as_str()),
        (0, "hi\ntest\nread hi\nhi\n0\ncd\ngone\n"),
        "{err}"
    );
    assert!(!std::env::temp_dir().join(&name).exists());
}

#[test]
fn dev_files_work_for_redirects_builtins_and_tests() {
    let dir = tempfile::tempdir().unwrap();
    let (code, out, err) = sh_in(
        dir.path(),
        "[ -e /dev/null ] && [ -c /dev/zero ] && [ -e /dev/urandom ] && echo exist; \
         cat /dev/null; wc -c < /dev/null; echo gone > /dev/null; \
         head -c 4 /dev/zero | od -An -tx1; head -c 16 /dev/urandom | wc -c; \
         head -c 3 < /dev/zero | wc -c; echo out > /dev/stdout; echo err > /dev/stderr; \
         echo in | cat /dev/stdin; exec 3>&1; echo fd3 > /dev/fd/3",
    );
    assert_eq!(
        (code, out.as_str()),
        (0, "exist\n0\n 00 00 00 00\n16\n3\nout\nin\nfd3\n"),
        "{err}"
    );
    assert_eq!(err, "err\n");
}

#[test]
fn process_substitutions_reach_programs_and_utilities() {
    let dir = tempfile::tempdir().unwrap();
    // Programs get named pipes, utilities the shell's own pipe ends; a pipe a program never
    // opens closes when it exits, so the list feeding it ends too.
    let (code, out, err) = sh_in(
        dir.path(),
        "cmd /c type <(printf 'one\\n'); \
         cmd /c type <(echo a) <(echo b) 2>/dev/null; \
         while read -r l; do cmd /c echo got-$l; done < <(printf 'x\\ny\\n'); \
         cmd /c rem <(seq 1 100000; echo done > done.txt); \
         for i in $(seq 100); do [ -s done.txt ] && break; sleep 0.1; done; cat done.txt; \
         diff <(echo a) <(cmd /c echo a | tr -d '\\r') && echo same; \
         cmd /c \"echo hi>\" >(cat > o.txt); \
         for i in $(seq 100); do [ -s o.txt ] && break; sleep 0.1; done; tr -d '\\r' < o.txt",
    );
    assert_eq!(
        (code, out.as_str()),
        (0, "one\na\nb\ngot-x\ngot-y\ndone\nsame\nhi\n"),
        "{err}"
    );
}

#[test]
fn ppid_umask_and_error_names() {
    let dir = tempfile::tempdir().unwrap();
    let (code, out, err) = sh_in(
        dir.path(),
        "[ \"$PPID\" -gt 0 ] && echo ppid; umask; umask 077; umask; umask -S; umask 022; \
         printf '%d\\n' x",
    );
    assert_eq!(
        (code, out.as_str()),
        (1, "ppid\n0022\n0077\nu=rwx,g=,o=\n0\n"),
        "{err}"
    );
    assert!(err.contains("printf: x: invalid number"), "{err}");
    assert!(!err.contains(".exe"), "{err}");
}

#[test]
fn shell_scripts_run_by_name_through_their_shebang() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("x.sh"),
        "#!/bin/bash\necho \"sb:$0:$1\"\nexit 5\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("e.sh"),
        "#!/usr/bin/env -S bash -e\nfalse\necho no\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("plain"), "echo plain $#\n").unwrap();
    std::fs::write(
        dir.path().join("p.py"),
        "#!/usr/bin/env python3\nprint(1)\n",
    )
    .unwrap();
    let (code, out, err) = sh_in(
        dir.path(),
        "./x.sh a; echo $?; ./e.sh; echo $?; ./plain 1 2; ./p.py; echo $?",
    );
    assert_eq!(
        (code, out.as_str()),
        (0, "sb:./x.sh:a\n5\n1\nplain 2\n126\n"),
        "{err}"
    );
    assert!(err.contains("python3"), "{err}");
}

#[test]
fn timeout_ends_the_whole_tree_of_a_program() {
    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("grandchild.pid");
    let exe = std::env::current_exe().unwrap();
    let started = Instant::now();
    // cmd.exe starts the sleeper: a grandchild of the shell, which must end too.
    let (code, out, err) = sh_in(
        dir.path(),
        &format!(
            "export {ROLE}=sleeper {PID_FILE}='{}'; \
             timeout 3 cmd /c '{}' --exact role --nocapture > /dev/null; echo $?",
            pid_file.display(),
            exe.display()
        ),
    );
    assert_eq!((code, out.as_str()), (0, "124\n"), "{err}");
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );
    let pid: u32 = std::fs::read_to_string(&pid_file)
        .expect("the grandchild started")
        .trim()
        .parse()
        .unwrap();
    assert!(
        process_exits(pid, Duration::from_secs(5)),
        "the grandchild survived"
    );
}

#[test]
fn ctrl_break_ends_the_worker_and_its_children() {
    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("child.pid");
    let exe = std::env::current_exe().unwrap();
    let child = format!(
        "{ROLE}=sleeper '{}' --exact role --nocapture",
        exe.display()
    );
    // CREATE_NEW_PROCESS_GROUP, as the task runner starts the worker.
    let mut worker = Command::new(&exe)
        .args(["--exact", "role", "--nocapture"])
        .env(ROLE, "worker")
        .env(COMMAND, &child)
        .env(PID_FILE, &pid_file)
        .creation_flags(0x0000_0200)
        .spawn()
        .unwrap();
    let pid = wait_for(Duration::from_secs(60), || {
        std::fs::read_to_string(&pid_file)
            .ok()
            .and_then(|text| text.trim().parse::<u32>().ok())
    })
    .expect("the worker's child started");
    assert!(
        !process_exits(pid, Duration::ZERO),
        "the child runs (and the probe sees it)"
    );

    use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, GenerateConsoleCtrlEvent};
    // SAFETY: a console event to the group this test created.
    let sent = unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, worker.id()) };
    assert_ne!(sent, 0, "{}", std::io::Error::last_os_error());

    let exited = wait_for(Duration::from_secs(10), || worker.try_wait().unwrap());
    if exited.is_none() {
        let _ = worker.kill();
    }
    // The shell takes Ctrl-Break as SIGTERM, which it does not trap: 128+15.
    assert_eq!(
        exited.and_then(|status| status.code()),
        Some(143),
        "the worker survived Ctrl-Break or exited on its own"
    );
    assert!(
        process_exits(pid, Duration::from_secs(10)),
        "the worker's child survived Ctrl-Break"
    );
}

#[test]
fn ctrl_break_runs_the_term_trap_once_the_foreground_program_ends() {
    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("child.pid");
    let out = dir.path().join("trap.txt");
    let exe = std::env::current_exe().unwrap();
    let command = format!(
        "trap 'echo trapped >> \"{out}\"' TERM; \
         {ROLE}=sleeper '{exe}' --exact role --nocapture; echo after >> \"{out}\"",
        out = out.display(),
        exe = exe.display()
    );
    let mut worker = Command::new(&exe)
        .args(["--exact", "role", "--nocapture"])
        .env(ROLE, "worker")
        .env(COMMAND, &command)
        .env(PID_FILE, &pid_file)
        .creation_flags(0x0000_0200)
        .spawn()
        .unwrap();
    let pid = wait_for(Duration::from_secs(60), || {
        std::fs::read_to_string(&pid_file)
            .ok()
            .and_then(|text| text.trim().parse::<u32>().ok())
    })
    .expect("the worker's child started");

    use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, GenerateConsoleCtrlEvent};
    // SAFETY: a console event to the group this test created.
    let sent = unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, worker.id()) };
    assert_ne!(sent, 0, "{}", std::io::Error::last_os_error());

    let exited = wait_for(Duration::from_secs(10), || worker.try_wait().unwrap());
    if exited.is_none() {
        let _ = worker.kill();
    }
    assert!(exited.is_some(), "the worker did not end");
    assert!(
        process_exits(pid, Duration::from_secs(10)),
        "the child survived"
    );
    // The child died of the event; then the trap ran and the script went on.
    let text = std::fs::read_to_string(&out).unwrap_or_default();
    assert_eq!(text.replace("\r\n", "\n"), "trapped\nafter\n");
}

#[test]
fn kill_ends_a_background_program_by_its_pid() {
    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("child.pid");
    let exe = std::env::current_exe().unwrap();
    let (code, out, err) = sh_in(
        dir.path(),
        &format!(
            "export {ROLE}=sleeper {PID_FILE}='{}'; \
             '{}' --exact role --nocapture > /dev/null & pid=$!; \
             while [ ! -s child.pid ]; do sleep 0.1; done; \
             [ \"$(cat child.pid)\" = \"$pid\" ] && echo real-pid; \
             kill -0 $pid && echo alive; [ \"$(jobs -p)\" = \"$pid\" ] && echo listed; \
             kill $pid; wait $pid; echo rc=$?",
            pid_file.display(),
            exe.display()
        ),
    );
    assert_eq!(
        (code, out.as_str()),
        (0, "real-pid\nalive\nlisted\nrc=143\n"),
        "{err}"
    );
    let pid: u32 = std::fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(
        process_exits(pid, Duration::from_secs(5)),
        "the program survived"
    );
}

#[test]
fn kill_gives_a_background_program_ctrl_break_to_clean_up() {
    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("child.pid");
    let exe = std::env::current_exe().unwrap();
    let (code, out, err) = sh_in(
        dir.path(),
        &format!(
            "export {ROLE}=cleaner {PID_FILE}='{}'; \
             '{}' --exact role --nocapture > /dev/null & pid=$!; \
             while [ ! -s child.pid ]; do sleep 0.1; done; \
             kill $pid; echo kill=$?; wait $pid; echo rc=$?; cat child.pid.cleaned",
            pid_file.display(),
            exe.display()
        ),
    );
    // Ctrl-Break reached the program, which cleaned up and exited on its own (status 3).
    assert_eq!(
        (code, out.as_str()),
        (0, "kill=0\nrc=3\ncleaned\n"),
        "{err}"
    );
}

#[test]
fn kill_ends_other_processes_and_refuses_signals_windows_lacks() {
    let dir = tempfile::tempdir().unwrap();
    let exe = std::env::current_exe().unwrap();
    let pid_file = dir.path().join("other.pid");
    let mut other = Command::new(&exe)
        .args(["--exact", "role", "--nocapture"])
        .env(ROLE, "sleeper")
        .env(PID_FILE, &pid_file)
        .spawn()
        .unwrap();
    let pid = other.id();
    let (code, out, err) = sh_in(
        dir.path(),
        &format!(
            "kill -0 {pid}; echo probe=$?; kill -USR1 {pid}; echo usr1=$?; \
             kill -9 {pid}; echo kill=$?; kill -0 4194302; echo none=$?"
        ),
    );
    assert_eq!(
        (code, out.as_str()),
        (0, "probe=0\nusr1=1\nkill=0\nnone=1\n"),
        "{err}"
    );
    assert!(err.contains("Operation not supported"), "{err}");
    let status = wait_for(Duration::from_secs(5), || other.try_wait().unwrap());
    if status.is_none() {
        let _ = other.kill();
    }
    assert_eq!(status.and_then(|status| status.code()), Some(137));
}

/// The worker (`ROLE=worker`: runs `COMMAND` in the shell) and its child (`ROLE=sleeper`:
/// writes its pid, then sleeps; `ROLE=cleaner`: the same, and cleans up and exits with 3 on
/// Ctrl-Break); a no-op in a normal test run.
#[test]
fn role() {
    match std::env::var(ROLE).as_deref() {
        Ok("worker") => {
            let command = std::env::var(COMMAND).unwrap();
            let code = pled_harness_shell::run(&command).unwrap();
            std::process::exit(i32::from(code));
        }
        Ok("sleeper") => {
            let pid_file = std::env::var(PID_FILE).unwrap();
            std::fs::write(pid_file, std::process::id().to_string()).unwrap();
            std::thread::sleep(Duration::from_secs(60));
            std::process::exit(0);
        }
        Ok("cleaner") => {
            /// Writes `<pid file>.cleaned` and exits with status 3 on Ctrl-Break.
            unsafe extern "system" fn on_ctrl(event: u32) -> windows_sys::core::BOOL {
                use windows_sys::Win32::System::Console::CTRL_BREAK_EVENT;
                if event != CTRL_BREAK_EVENT {
                    return 0;
                }
                let pid_file = std::env::var(PID_FILE).unwrap();
                std::fs::write(format!("{pid_file}.cleaned"), "cleaned\n").unwrap();
                std::process::exit(3);
            }
            // SAFETY: registers a handler that only writes a file and exits.
            let added = unsafe {
                windows_sys::Win32::System::Console::SetConsoleCtrlHandler(Some(on_ctrl), 1)
            };
            assert_ne!(added, 0, "{}", std::io::Error::last_os_error());
            let pid_file = std::env::var(PID_FILE).unwrap();
            std::fs::write(pid_file, std::process::id().to_string()).unwrap();
            std::thread::sleep(Duration::from_secs(60));
            std::process::exit(0);
        }
        _ => {}
    }
}

fn wait_for<T>(limit: Duration, mut probe: impl FnMut() -> Option<T>) -> Option<T> {
    let start = Instant::now();
    loop {
        if let Some(value) = probe() {
            return Some(value);
        }
        if start.elapsed() > limit {
            return None;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Whether process `pid` is gone, or ends within `limit`.
fn process_exits(pid: u32, limit: Duration) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    // SAFETY: plain handle calls; the handle is closed before returning.
    unsafe {
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if handle.is_null() {
            return true;
        }
        let millis = u32::try_from(limit.as_millis()).unwrap_or(u32::MAX);
        let gone = WaitForSingleObject(handle, millis) == WAIT_OBJECT_0;
        CloseHandle(handle);
        gone
    }
}
