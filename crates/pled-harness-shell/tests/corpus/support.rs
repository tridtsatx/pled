//! Shared corpus loading, isolation and judging for the library and the built `pled` binary.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Os {
    Windows,
    Unix,
}

impl Os {
    const HERE: Os = if cfg!(windows) { Os::Windows } else { Os::Unix };

    fn parse(word: &str) -> Os {
        match word {
            "windows" => Os::Windows,
            "unix" => Os::Unix,
            other => panic!("unknown os `{other}` (windows|unix)"),
        }
    }
}

struct Known {
    label: String,
    os: Option<Os>,
    reason: String,
}

pub(crate) struct Case {
    id: String,
    topic: String,
    pub(crate) script: String,
    expected: String,
    status: u8,
    os: Option<Os>,
    known: Option<Known>,
    out_path: PathBuf,
}

impl Case {
    fn applies(&self) -> bool {
        self.os.is_none_or(|os| os == Os::HERE)
    }

    fn known_here(&self) -> Option<&Known> {
        self.known
            .as_ref()
            .filter(|known| known.os.is_none_or(|os| os == Os::HERE))
    }
}

fn parse_case(path: &Path, root: &Path) -> Case {
    let script = fs::read_to_string(path).expect("read script");
    let id = path
        .strip_prefix(root)
        .expect("under root")
        .with_extension("")
        .to_string_lossy()
        .replace('\\', "/");
    let topic = id.split('/').next().expect("topic").to_string();
    let (mut status, mut os, mut known) = (0u8, None, None);
    for line in script.lines().take_while(|line| line.starts_with('#')) {
        let Some((key, value)) = line[1..].split_once(':') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "status" => status = value.parse().unwrap_or_else(|_| panic!("{id}: bad status")),
            "os" => os = Some(Os::parse(value)),
            "known-fail" => {
                let (head, reason) = value.split_once(' ').unwrap_or((value, ""));
                let (label, at) = head
                    .split_once('@')
                    .map_or((head, None), |(l, o)| (l, Some(o)));
                known = Some(Known {
                    label: label.to_string(),
                    os: at.map(Os::parse),
                    reason: reason.trim().to_string(),
                });
            }
            _ => {}
        }
    }
    let out_path = path.with_extension("out");
    let expected = match fs::read_to_string(&out_path) {
        Ok(expected) => expected,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => panic!("{id}: read expectation: {error}"),
    };
    Case {
        id,
        topic,
        script,
        expected,
        status,
        os,
        known,
        out_path,
    }
}

fn load_cases(root: &Path) -> Vec<Case> {
    let mut paths = Vec::new();
    for topic in fs::read_dir(root).expect("corpus dir") {
        let topic = topic.expect("corpus entry");
        if topic.path().is_dir() {
            for file in fs::read_dir(topic.path()).expect("topic dir") {
                let path = file.expect("case entry").path();
                if path.extension().is_some_and(|ext| ext == "sh") {
                    paths.push(path);
                }
            }
        }
    }
    paths.sort();
    paths
        .iter()
        .map(|path| parse_case(path, root))
        .filter(Case::applies)
        .collect()
}

pub(crate) struct Run {
    pub(crate) code: i32,
    pub(crate) stdout: String,
}

fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.replace("\r\n", "\n").split_inclusive('\n') {
        let rest = line.strip_prefix("bash: line ").and_then(|rest| {
            let digits = rest.chars().take_while(char::is_ascii_digit).count();
            rest[digits..].strip_prefix(": ").filter(|_| digits > 0)
        });
        match rest {
            Some(rest) => {
                out.push_str("bash: ");
                out.push_str(rest);
            }
            None => out.push_str(line),
        }
    }
    out
}

/// All backends inherit the same controlled environment, never agent policy or user rc files.
pub(crate) fn command(exe: &Path, cwd: &Path) -> Command {
    let mut command = Command::new(exe);
    command.env_clear().current_dir(cwd);
    #[cfg(unix)]
    command.env("PATH", "/usr/bin:/bin");
    #[cfg(windows)]
    for key in [
        "PATH",
        "PATHEXT",
        "SystemRoot",
        "SystemDrive",
        "WINDIR",
        "COMSPEC",
    ] {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
    command
        .env("HOME", cwd)
        .env("USERPROFILE", cwd)
        .env("PWD", cwd)
        .env("TMPDIR", cwd)
        .env("TEMP", cwd)
        .env("TMP", cwd)
        .env("LC_ALL", "C.UTF-8");
    command
}

/// Files avoid pipe backpressure; the process group is killed even after a successful exit.
pub(crate) fn run_process(
    mut command: Command,
    out: &Path,
    stdout_is_out: bool,
) -> Result<Run, String> {
    let stdout = if stdout_is_out {
        let file = fs::OpenOptions::new()
            .append(true)
            .open(out)
            .map_err(|error| error.to_string())?;
        Stdio::from(file)
    } else {
        Stdio::null()
    };
    command
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    let deadline = Instant::now() + TIMEOUT;
    let result = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status.code().unwrap_or(-1)),
            Ok(None) if Instant::now() > deadline => {
                break Err(format!("timed out after {}s", TIMEOUT.as_secs()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(error) => break Err(error.to_string()),
        }
    };
    #[cfg(unix)]
    // SAFETY: this is the group created above, and the child's id fits pid_t.
    unsafe {
        libc::killpg(child.id() as libc::pid_t, libc::SIGKILL);
    }
    // shortcut: Windows kills only the shell; use a Job Object for descendant cleanup there.
    let _ = child.kill();
    let _ = child.wait();
    let code = result?;
    let bytes = fs::read(out).map_err(|error| error.to_string())?;
    Ok(Run {
        code,
        stdout: normalize(&String::from_utf8_lossy(&bytes)),
    })
}

fn mismatch(case: &Case, run: &Run) -> Option<String> {
    if run.stdout == case.expected && run.code == i32::from(case.status) {
        return None;
    }
    Some(format!(
        "exit {} (expected {})\n--- expected stdout\n{}--- actual stdout\n{}---",
        run.code, case.status, case.expected, run.stdout
    ))
}

#[derive(Default)]
struct Tally {
    pass: usize,
    known: BTreeMap<String, usize>,
}

/// Every backend uses all applicable cases and the same expectations and known-failure rules.
/// Blessing is explicit and writes nothing until every run's exit status has been validated.
pub(crate) fn check(
    root: &Path,
    honour_known: bool,
    bless: bool,
    run: impl Fn(&Case, &Path, &Path) -> Result<Run, String> + Sync,
) {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    const WORKERS: usize = 4;
    let cases = load_cases(root);
    assert!(!cases.is_empty(), "no applicable corpus cases");
    let next = AtomicUsize::new(0);
    let results = Mutex::new(BTreeMap::new());
    std::thread::scope(|scope| {
        for _ in 0..WORKERS {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(case) = cases.get(index) else { return };
                    let dir = tempfile::tempdir().expect("tempdir");
                    let out = tempfile::NamedTempFile::new().expect("tempfile");
                    let result = run(case, dir.path(), out.path());
                    results.lock().expect("results").insert(index, result);
                }
            });
        }
    });
    let mut results = results.into_inner().expect("results");
    let mut tallies: BTreeMap<String, Tally> = BTreeMap::new();
    let mut problems = Vec::new();
    let mut updates = Vec::new();
    for (index, case) in cases.iter().enumerate() {
        let run = match results.remove(&index).expect("every applicable case ran") {
            Ok(run) => run,
            Err(error) => {
                problems.push(format!("FAIL {}: {error}", case.id));
                continue;
            }
        };
        if bless {
            if run.code == i32::from(case.status) {
                updates.push((&case.out_path, run.stdout));
            } else {
                problems.push(format!(
                    "{}: exit {}, header says {}",
                    case.id, run.code, case.status
                ));
            }
            continue;
        }
        let tally = tallies.entry(case.topic.clone()).or_default();
        match (
            mismatch(case, &run),
            case.known_here().filter(|_| honour_known),
        ) {
            (None, None) => {
                tally.pass += 1;
                println!("pass        {}", case.id);
            }
            (Some(_), Some(known)) => {
                *tally.known.entry(known.label.clone()).or_default() += 1;
                println!("known-fail  {} [{}] {}", case.id, known.label, known.reason);
            }
            (None, Some(known)) => problems.push(format!(
                "UNEXPECTED PASS {}: it passes now, remove its `known-fail: {}` marker",
                case.id, known.label
            )),
            (Some(diff), None) => problems.push(format!("FAIL {}\n{diff}", case.id)),
        }
    }
    println!("\n{} applicable corpus cases", cases.len());
    if !bless {
        println!("topic            pass  known-fail");
        let mut by_label: BTreeMap<&str, usize> = BTreeMap::new();
        for (topic, tally) in &tallies {
            let known: usize = tally.known.values().sum();
            println!("{topic:<16} {:>4}  {known:>10}", tally.pass);
            for (label, count) in &tally.known {
                *by_label.entry(label).or_default() += count;
            }
        }
        println!("known failures by work package: {by_label:?}");
    }
    assert!(
        problems.is_empty(),
        "{} corpus case(s) off:\n{}",
        problems.len(),
        problems.join("\n")
    );
    for (path, output) in updates {
        fs::write(path, output).expect("write .out");
    }
}
