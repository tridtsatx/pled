//! Builtins for commands Windows lacks or has differently: `bash`/`sh` (a child shell,
//! [`crate::child`]), `sleep` that leaves the runtime free, GNU `timeout` (Windows'
//! `timeout.exe` only waits for a key), and `ulimit` (Windows has no resource limits a
//! script can set).

use std::time::Duration;

use brush_core::builtins::Builtin;
use brush_core::{ExecutionContext, ExecutionResult};

use crate::Extensions;
use crate::child;
use crate::exec::run_argv;
use crate::launcher::KillScope;
use crate::utils::{Call, exported, inherited_fds, write_all};

pub(crate) struct ChildShell;
pub(crate) struct Sleep;
pub(crate) struct Timeout;
pub(crate) struct Ulimit;

impl Builtin<Extensions> for Call<ChildShell> {
    type Error = brush_core::Error;

    async fn execute(
        self,
        context: ExecutionContext<'_, Extensions>,
    ) -> Result<ExecutionResult, Self::Error> {
        if self.args.first().map(String::as_str) == Some("--version") {
            let version = context.shell.env_str("BASH_VERSION").unwrap_or_default();
            let text = format!(
                "rush-p (Pled's embedded shell), bash {version} compatible, running as `{}`\n",
                self.name
            );
            write_all(&context, text.as_bytes(), "")?;
            return Ok(ExecutionResult::success());
        }
        let invocation = match child::parse(&self.name, &self.args) {
            Ok(invocation) => invocation,
            Err(message) => {
                write_all(&context, b"", &format!("{}: {message}", self.name))?;
                return Ok(ExecutionResult::new(2));
            }
        };
        let env = exported(context.shell);
        let cwd = context.shell.working_dir().to_path_buf();
        let fds = inherited_fds(&context);
        let inherited = crate::Inherited::of(context.shell);
        let code = Box::pin(child::run(invocation, env, cwd, fds, inherited)).await?;
        Ok(ExecutionResult::new(code))
    }
}

/// The total of `sleep`'s or `timeout`'s intervals, `None` for an endless one.
fn interval(texts: &[String]) -> Result<Option<Duration>, String> {
    let mut total = 0.0f64;
    for text in texts {
        let seconds = pled_harness_coreutils::interval_seconds(text)
            .ok_or_else(|| format!("invalid time interval '{text}'"))?;
        total += seconds;
    }
    // Past a century is as good as endless (and would overflow an `Instant`).
    if total.is_finite() && total < 3.2e9 {
        Ok(Some(Duration::from_secs_f64(total)))
    } else {
        Ok(None)
    }
}

impl Builtin<Extensions> for Call<Sleep> {
    type Error = brush_core::Error;

    async fn execute(
        self,
        context: ExecutionContext<'_, Extensions>,
    ) -> Result<ExecutionResult, Self::Error> {
        let operands = match self.args.first().map(String::as_str) {
            Some("--") => &self.args[1..],
            Some(flag)
                if flag.starts_with('-')
                    && flag.len() > 1
                    && !flag[1..].starts_with('.')
                    && !flag.as_bytes()[1].is_ascii_digit() =>
            {
                write_all(&context, b"", &format!("sleep: unsupported option {flag}"))?;
                return Ok(ExecutionResult::new(2));
            }
            _ => &self.args[..],
        };
        if operands.is_empty() {
            write_all(&context, b"", "sleep: missing operand")?;
            return Ok(ExecutionResult::new(1));
        }
        match interval(operands) {
            Ok(Some(duration)) => tokio::time::sleep(duration).await,
            Ok(None) => std::future::pending::<()>().await,
            Err(message) => {
                write_all(&context, b"", &format!("sleep: {message}"))?;
                return Ok(ExecutionResult::new(1));
            }
        }
        Ok(ExecutionResult::success())
    }
}

/// `timeout [OPTION...] DURATION COMMAND [ARG...]`, parsed.
#[derive(Debug, PartialEq)]
pub(crate) struct TimeoutCall {
    /// `None`: no limit (a zero duration).
    pub(crate) limit: Option<Duration>,
    /// The signal's name and number, for the status and `-v`.
    pub(crate) signal: (&'static str, u8),
    pub(crate) kill_after: Option<Duration>,
    pub(crate) preserve_status: bool,
    pub(crate) verbose: bool,
    pub(crate) command: Vec<String>,
}

const SIGNALS: &[(&str, u8)] = &[
    ("HUP", 1),
    ("INT", 2),
    ("QUIT", 3),
    ("KILL", 9),
    ("USR1", 10),
    ("USR2", 12),
    ("PIPE", 13),
    ("ALRM", 14),
    ("TERM", 15),
];

fn signal(text: &str) -> Option<(&'static str, u8)> {
    if let Ok(number) = text.parse::<u8>() {
        return SIGNALS.iter().copied().find(|(_, n)| *n == number);
    }
    let name = text.to_ascii_uppercase();
    let name = name.strip_prefix("SIG").unwrap_or(&name);
    SIGNALS.iter().copied().find(|(n, _)| *n == name)
}

/// An error is worded for `timeout: ...` (status 125).
pub(crate) fn parse_timeout(args: &[String]) -> Result<TimeoutCall, String> {
    let mut call = TimeoutCall {
        limit: None,
        signal: ("TERM", 15),
        kill_after: None,
        preserve_status: false,
        verbose: false,
        command: Vec::new(),
    };
    let mut i = 0;
    while let Some(arg) = args.get(i) {
        let mut value = |inline: Option<&str>| -> Result<String, String> {
            if let Some(inline) = inline.filter(|v| !v.is_empty()) {
                return Ok(inline.to_string());
            }
            i += 1;
            args.get(i)
                .cloned()
                .ok_or_else(|| format!("option requires an argument -- '{arg}'"))
        };
        match arg.as_str() {
            "--" => {
                i += 1;
                break;
            }
            "--preserve-status" => call.preserve_status = true,
            "-v" | "--verbose" => call.verbose = true,
            "--foreground" => {
                return Err("--foreground is not supported here (there is no terminal)".into());
            }
            other if other.starts_with("-s") || other.starts_with("--signal") => {
                let inline = other
                    .strip_prefix("--signal=")
                    .or_else(|| other.strip_prefix("-s"));
                let text = value(inline.filter(|_| other != "--signal"))?;
                call.signal = signal(&text).ok_or_else(|| format!("{text}: invalid signal"))?;
            }
            other if other.starts_with("-k") || other.starts_with("--kill-after") => {
                let inline = other
                    .strip_prefix("--kill-after=")
                    .or_else(|| other.strip_prefix("-k"));
                let text = value(inline.filter(|_| other != "--kill-after"))?;
                call.kill_after = Some(
                    interval(std::slice::from_ref(&text))?
                        .ok_or_else(|| format!("invalid time interval '{text}'"))?,
                );
            }
            other if other.starts_with('-') && other.len() > 1 => {
                return Err(format!("unsupported option {other}"));
            }
            _ => break,
        }
        i += 1;
    }
    let Some((duration, command)) = args[i.min(args.len())..].split_first() else {
        return Err("missing operand".into());
    };
    if command.is_empty() {
        return Err(format!("missing operand after '{duration}'"));
    }
    call.limit = interval(std::slice::from_ref(duration))?.filter(|d| !d.is_zero());
    call.command = command.to_vec();
    Ok(call)
}

impl TimeoutCall {
    /// The status when the command ran out of time: 124, or the signal's as the command's
    /// own with `--preserve-status` or for `KILL` (GNU).
    pub(crate) fn timed_out_status(&self) -> u8 {
        if self.preserve_status || self.signal.1 == 9 {
            128 + self.signal.1
        } else {
            124
        }
    }
}

/// GNU `timeout`. The command (a function, a builtin or a program) runs in a subshell, as
/// GNU's child would; its programs, and theirs, start in a [`KillScope`]. When time runs
/// out every one of them ends at once, whatever the signal: Windows has no signals to
/// deliver, so `-s` sets only the status, and `-k` is met before it could matter. In-process
/// work stops at its next await (a utility at its next write).
impl Builtin<Extensions> for Call<Timeout> {
    type Error = brush_core::Error;

    async fn execute(
        self,
        context: ExecutionContext<'_, Extensions>,
    ) -> Result<ExecutionResult, Self::Error> {
        let call = match parse_timeout(&self.args) {
            Ok(call) => call,
            Err(message) => {
                write_all(&context, b"", &format!("timeout: {message}"))?;
                return Ok(ExecutionResult::new(125));
            }
        };
        let scope = KillScope::new(context.shell.process_launcher())?;
        let mut subshell = context.shell.clone();
        *subshell.process_launcher_mut() = context.shell.process_launcher().within(scope.clone());
        let run = run_argv(&subshell, &context.params, &call.command);
        let Some(limit) = call.limit else {
            return Ok(ExecutionResult::new(run.await?));
        };
        match tokio::time::timeout(limit, run).await {
            Ok(code) => Ok(ExecutionResult::new(code?)),
            Err(_elapsed) => {
                if call.verbose {
                    let message = format!(
                        "timeout: sending signal {} to command '{}'",
                        call.signal.0, call.command[0]
                    );
                    write_all(&context, b"", &message)?;
                }
                scope.terminate();
                Ok(ExecutionResult::new(call.timed_out_status()))
            }
        }
    }
}

/// `ulimit`'s resources, as bash lists them with `-a`.
const RESOURCES: &[(char, &str)] = &[
    ('R', "real-time non-blocking time  (microseconds, -R)"),
    ('c', "core file size              (blocks, -c)"),
    ('d', "data seg size               (kbytes, -d)"),
    ('e', "scheduling priority                 (-e)"),
    ('f', "file size                   (blocks, -f)"),
    ('i', "pending signals                     (-i)"),
    ('l', "max locked memory           (kbytes, -l)"),
    ('m', "max memory size             (kbytes, -m)"),
    ('n', "open files                          (-n)"),
    ('p', "pipe size                (512 bytes, -p)"),
    ('q', "POSIX message queues         (bytes, -q)"),
    ('r', "real-time priority                  (-r)"),
    ('s', "stack size                  (kbytes, -s)"),
    ('t', "cpu time                   (seconds, -t)"),
    ('u', "max user processes                  (-u)"),
    ('v', "virtual memory              (kbytes, -v)"),
    ('x', "file locks                          (-x)"),
];

/// `ulimit [-HSa] [-RcdefilmnpqrstuvxPT] [LIMIT]`: every limit is reported `unlimited`
/// (Windows has no per-process limits of this kind); setting one to `unlimited` is
/// accepted (it already is), any other value is refused. Returns output, error, status.
pub(crate) fn ulimit(args: &[String]) -> (String, String, u8) {
    let mut all = false;
    let mut chosen: Vec<char> = Vec::new();
    let mut value = None;
    for arg in args {
        match arg.strip_prefix('-') {
            Some(flags) if !flags.is_empty() => {
                for flag in flags.chars() {
                    match flag {
                        'a' => all = true,
                        'H' | 'S' => {}
                        other if RESOURCES.iter().any(|(c, _)| *c == other) => chosen.push(other),
                        other => {
                            let error = format!(
                                "ulimit: -{other}: invalid option\nulimit: usage: ulimit [-SHabcdefiklmnpqrstuvxPRT] [limit]"
                            );
                            return (String::new(), error, 2);
                        }
                    }
                }
            }
            _ if value.is_none() => value = Some(arg.clone()),
            _ => {
                return (
                    String::new(),
                    format!("ulimit: {arg}: too many arguments"),
                    2,
                );
            }
        }
    }
    if all {
        let out = RESOURCES
            .iter()
            .map(|(_, label)| format!("{label} unlimited\n"))
            .collect();
        return (out, String::new(), 0);
    }
    if chosen.is_empty() {
        chosen.push('f');
    }
    let label = |c: char| {
        RESOURCES
            .iter()
            .find(|(r, _)| *r == c)
            .map_or("", |(_, label)| label.split("  ").next().unwrap_or(label))
    };
    match value {
        None => {
            let out = if chosen.len() == 1 {
                "unlimited\n".to_string()
            } else {
                chosen
                    .iter()
                    .filter_map(|c| RESOURCES.iter().find(|(r, _)| r == c))
                    .map(|(_, label)| format!("{label} unlimited\n"))
                    .collect()
            };
            (out, String::new(), 0)
        }
        Some(v) if v == "unlimited" || v == "infinity" => (String::new(), String::new(), 0),
        Some(v) if v.parse::<u64>().is_ok() || v == "hard" || v == "soft" => {
            let errors: String = chosen
                .iter()
                .map(|c| {
                    format!(
                        "ulimit: {}: cannot modify limit: not supported on Windows\n",
                        label(*c).trim()
                    )
                })
                .collect();
            (String::new(), errors, 1)
        }
        Some(v) => (String::new(), format!("ulimit: {v}: invalid number"), 1),
    }
}

impl Builtin<Extensions> for Call<Ulimit> {
    type Error = brush_core::Error;

    async fn execute(
        self,
        context: ExecutionContext<'_, Extensions>,
    ) -> Result<ExecutionResult, Self::Error> {
        let (out, err, code) = ulimit(&self.args);
        write_all(&context, out.as_bytes(), err.trim_end())?;
        Ok(ExecutionResult::new(code))
    }
}

#[cfg(test)]
#[path = "commands_tests.rs"]
mod commands_tests;
