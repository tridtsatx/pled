//! Builtins this shell adds to brush's: the in-process utilities, `env` and `printenv` over
//! the shell's own exports, and the registration of the rest ([`register`]).

use std::collections::HashMap;
use std::io::{Read, Write};
use std::marker::PhantomData;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use brush_core::builtins::{
    Builtin, ContentOptions, ContentType, Invocation, ParseArgs, Registration, UsageError,
};
use brush_core::openfiles::{OpenFile, OpenFiles};
use brush_core::{ExecutionContext, ExecutionResult, Shell, ShellFd, ShellValue, SourceInfo};
use pled_harness_coreutils::{MAX_INPUT_BYTES, OpenOperands, UTILS};
use pled_harness_types::shell_worker::ShellErrorKind;

use crate::awk_host::ShellHost;
use crate::commands::{ChildShell, Sleep, Timeout, Ulimit};
use crate::exec::{Find, Xargs};
use crate::msys::native_arg;
use crate::{Extensions, Inherited};

#[cfg(test)]
#[path = "utils_tests.rs"]
mod utils_tests;

type Registry = HashMap<String, Registration<Extensions>>;

/// Adds the utilities brush lacks (its `echo`, `printf`, `pwd`, `test` and `true` are the
/// bash ones and stay), and the commands this shell runs itself: `env`/`printenv` over the
/// shell's exports, `bash`/`sh` as child shells, `xargs` and `find` that run any command,
/// `timeout`, an async `sleep` and `ulimit` ([`crate::commands`], [`crate::exec`]).
pub(crate) fn register(builtins: &mut Registry) {
    for name in UTILS {
        if !builtins.contains_key(*name) {
            builtins.insert((*name).to_string(), Registration::of::<Call<Util>>());
        }
    }
    let ours = [
        ("env", Registration::of::<Call<Env>>()),
        ("printenv", Registration::of::<Call<Env>>()),
        ("bash", Registration::of::<Call<ChildShell>>()),
        ("sh", Registration::of::<Call<ChildShell>>()),
        ("xargs", Registration::of::<Call<Xargs>>()),
        ("find", Registration::of::<Call<Find>>()),
        ("timeout", Registration::of::<Call<Timeout>>()),
        ("sleep", Registration::of::<Call<Sleep>>()),
        ("ulimit", Registration::of::<Call<Ulimit>>()),
    ];
    for (name, registration) in ours {
        builtins.insert(name.to_string(), registration);
    }
}

/// One invocation, its words as given. `K` picks the behaviour.
pub(crate) struct Call<K> {
    pub(crate) name: String,
    pub(crate) args: Vec<String>,
    kind: PhantomData<K>,
}

pub(crate) struct Util;
pub(crate) struct Env;

impl<K: Send> ParseArgs for Call<K> {
    fn content(
        name: &str,
        _content_type: ContentType,
        _options: &ContentOptions,
    ) -> Result<String, brush_core::Error> {
        Ok(format!("{name}: built-in utility\n"))
    }

    fn parse(invocation: Invocation<'_>) -> Result<Self, UsageError> {
        Ok(Self {
            name: invocation.name().to_string(),
            args: invocation.args().iter().map(ToString::to_string).collect(),
            kind: PhantomData,
        })
    }
}

impl Builtin<Extensions> for Call<Util> {
    type Error = brush_core::Error;

    async fn execute(
        self,
        context: ExecutionContext<'_, Extensions>,
    ) -> Result<ExecutionResult, Self::Error> {
        let args: Vec<String> = self
            .args
            .iter()
            .map(|arg| native_arg(arg, false).into_owned())
            .collect();
        run_util(&context, &self.name, &args).await
    }
}

/// Runs utility `name` with `args` (paths already native) on a blocking thread, so a long
/// one (a big `grep -r`, `yes`) leaves the runtime to the shell's other tasks (the other
/// stages of its pipeline). Output streams to stdout as the utility makes it
/// ([`pled_harness_coreutils::run_streaming`]); a run the shell abandons (a `timeout`) stops
/// at its next write.
pub(crate) async fn run_util(
    context: &ExecutionContext<'_, Extensions>,
    name: &str,
    args: &[String],
) -> Result<ExecutionResult, brush_core::Error> {
    let cwd = context.shell.working_dir().to_path_buf();
    let mut args = args.to_vec();
    let mut input: Option<OpenFile> = None;
    let mut open: OpenOperands = Vec::new();
    for arg in &mut args {
        // The shell's standard input, which need not be the process's.
        if arg == "/dev/stdin" || arg == "/dev/fd/0" {
            "-".clone_into(arg);
            continue;
        }
        // An endless device (`/dev/zero`) or a pipe is read as `head` needs it, as its input;
        // other utilities read up to their limit and refuse more. A descriptor of the shell's
        // (`<(cmd)`, `>(cmd)`) is no path of the process's: the utility gets the shell's file.
        let stream = match shell_fd(context, arg) {
            Some(file) if name != "head" => {
                open.push((arg.clone(), Box::new(file)));
                continue;
            }
            Some(file) => Ok(file),
            None => {
                let Some(stream) = stream_operand(arg, &cwd) else {
                    continue;
                };
                if name != "head" {
                    if stream.is_err() || endless_device(arg).is_some() {
                        let message = format!(
                            "{name}: {arg}: endless input; read a prefix with `head -c N {arg}`"
                        );
                        write_all(context, b"", &message)?;
                        return Ok(ExecutionResult::new(1));
                    }
                    continue;
                }
                stream
            }
        };
        if input.is_some() {
            write_all(
                context,
                b"",
                &format!("head: {arg}: one stream operand at a time"),
            )?;
            return Ok(ExecutionResult::new(1));
        }
        input = Some(stream?);
        "-".clone_into(arg);
    }
    let input = match input {
        Some(stream) => Some(stream),
        None if pled_harness_coreutils::argscan::reads_stdin(name, &args) => {
            context.try_fd(OpenFiles::STDIN_FD)
        }
        None => None,
    };
    let need = if name == "head" {
        head_need(&args)
    } else {
        Need::All
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let _cancel_on_drop = CancelOnDrop(Arc::clone(&cancel));
    let cancel_flag = Arc::clone(&cancel);
    let mut sink = Cancellable {
        inner: context.stdout(),
        cancel,
    };
    // The environment the command runs with, `X=1 awk ...` included.
    let env = exported(context.shell);
    // awk starts its commands (`system()`, pipes) in child shells of this one.
    let host: Option<Arc<dyn pled_harness_coreutils::awk::Host>> = (name == "awk").then(|| {
        let stdout: Box<dyn Write + Send> = Box::new(context.stdout());
        let stderr: Box<dyn Write + Send> = Box::new(context.stderr());
        Arc::new(ShellHost::new(
            tokio::runtime::Handle::current(),
            env.clone(),
            cwd.clone(),
            inherited_fds(context),
            Inherited::of(context.shell),
            Cancellable {
                inner: stdout,
                cancel: Arc::clone(&cancel_flag),
            },
            stderr,
        )) as Arc<dyn pled_harness_coreutils::awk::Host>
    });
    let util = name.to_string();
    let out = tokio::task::spawn_blocking(move || {
        let stdin = match input {
            Some(file) if !file.is_terminal() => match read_input(file, need) {
                Ok(data) => Some(data),
                Err(e) => {
                    return pled_harness_coreutils::UtilOutput::error(1, format!("{util}: {e}"));
                }
            },
            Some(_) | None => None,
        };
        let mut run = || {
            pled_harness_coreutils::run_streaming(&util, &args, stdin.as_deref(), &cwd, &mut sink)
        };
        pled_harness_coreutils::with_env(env, || {
            pled_harness_coreutils::with_open_files(open, || match host {
                Some(host) => pled_harness_coreutils::awk::with_host(host, run),
                None => run(),
            })
        })
    })
    .await
    .map_err(std::io::Error::other)?;
    // A usage error (status 2) about an option: the tool's hint names this a subset.
    if out.code == 2
        && let Some(line) = out.stderr.lines().find(|line| line.contains("option"))
    {
        let report = &context.shell.error_formatter().report;
        report.record(ShellErrorKind::InvalidOption, name, line);
    }
    write_all(context, b"", &out.stderr)?;
    Ok(ExecutionResult::new(u8::try_from(out.code).unwrap_or(1)))
}

/// A file operand that is a stream rather than a file, opened: a device the shell emulates
/// (`/dev/zero` on Windows), or a character device or pipe (`/dev/zero`, a named pipe).
/// `None` for anything else, which the utility opens itself. The error of an emulated
/// device that cannot be opened is `Some(Err)`.
fn stream_operand(arg: &str, cwd: &Path) -> Option<std::io::Result<OpenFile>> {
    if let Some(device) = endless_device(arg) {
        return Some(device.open(false));
    }
    let path = cwd.join(arg);
    let meta = std::fs::metadata(&path).ok()?;
    if meta.is_file() || meta.is_dir() || arg == "/dev/null" {
        return None;
    }
    Some(std::fs::File::open(&path).map(OpenFile::from))
}

/// The file the shell has open at descriptor `N`, for operand `/dev/fd/N`.
fn shell_fd(context: &ExecutionContext<'_, Extensions>, arg: &str) -> Option<OpenFile> {
    let fd: ShellFd = arg.strip_prefix("/dev/fd/")?.parse().ok()?;
    context.try_fd(fd)
}

/// The descriptors a child shell inherits: the standard ones and those a script opens with
/// `exec 3>...`.
pub(crate) fn inherited_fds(
    context: &ExecutionContext<'_, Extensions>,
) -> HashMap<ShellFd, OpenFile> {
    const INHERITED_FDS: std::ops::Range<ShellFd> = 0..10;
    INHERITED_FDS
        .filter_map(|fd| context.try_fd(fd).map(|file| (fd, file)))
        .collect()
}

/// `/dev/zero` and `/dev/urandom` where the shell emulates them (Windows).
fn endless_device(arg: &str) -> Option<brush_core::extensions::Device> {
    use brush_core::extensions::Device;
    if !cfg!(windows) {
        return None;
    }
    crate::msys::device(arg).filter(|device| *device != Device::Null)
}

/// Sets the flag when the run's future is dropped: the shell abandoned it.
struct CancelOnDrop(Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// A writer that fails as a closed pipe once its run is abandoned.
pub(crate) struct Cancellable<W> {
    inner: W,
    cancel: Arc<AtomicBool>,
}

impl<W: Write> Write for Cancellable<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(std::io::ErrorKind::BrokenPipe.into());
        }
        self.inner.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// How much input `head` needs: it stops reading there, so `yes | head -3` and
/// `head -c 16 /dev/urandom` end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Need {
    All,
    Bytes(u64),
    Lines(u64),
}

/// `head`'s count, when it is a positive one (`-n N`, `-N`, `-c N`, `--lines=N`,
/// `--bytes=N`; the last wins); anything else needs all the input.
pub(crate) fn head_need(args: &[String]) -> Need {
    let mut need = Need::Lines(10);
    let mut i = 0;
    while let Some(arg) = args.get(i) {
        i += 1;
        let (flag, value) = match arg.as_str() {
            "-n" | "-c" | "--lines" | "--bytes" => {
                let Some(value) = args.get(i) else {
                    return Need::All;
                };
                i += 1;
                (arg.as_str(), value.as_str())
            }
            "--" => break,
            other => {
                if let Some(v) = other.strip_prefix("--lines=") {
                    ("-n", v)
                } else if let Some(v) = other.strip_prefix("--bytes=") {
                    ("-c", v)
                } else if let Some(v) = other.strip_prefix("-n").filter(|v| !v.is_empty()) {
                    ("-n", v)
                } else if let Some(v) = other.strip_prefix("-c").filter(|v| !v.is_empty()) {
                    ("-c", v)
                } else if let Some(v) = other
                    .strip_prefix('-')
                    .filter(|v| v.bytes().all(|b| b.is_ascii_digit()) && !v.is_empty())
                {
                    ("-n", v)
                } else {
                    continue;
                }
            }
        };
        let Ok(count) = value.parse::<u64>() else {
            return Need::All;
        };
        need = if matches!(flag, "-c" | "--bytes") {
            Need::Bytes(count)
        } else {
            Need::Lines(count)
        };
    }
    need
}

/// `file` up to what `need` asks for, and at most one byte over the utilities' limit (so
/// they refuse it).
pub(crate) fn read_input(file: impl Read, need: Need) -> std::io::Result<Vec<u8>> {
    let limit = MAX_INPUT_BYTES + 1;
    let mut data = Vec::new();
    match need {
        Need::All => {
            file.take(limit).read_to_end(&mut data)?;
        }
        Need::Bytes(count) => {
            file.take(count.min(limit)).read_to_end(&mut data)?;
        }
        Need::Lines(count) => {
            let mut file = file.take(limit);
            let mut lines = 0;
            let mut block = [0u8; 8192];
            while lines < count {
                let read = file.read(&mut block)?;
                if read == 0 {
                    break;
                }
                for (i, byte) in block[..read].iter().enumerate() {
                    if *byte == b'\n' {
                        lines += 1;
                        if lines == count {
                            data.extend_from_slice(&block[..=i]);
                            return Ok(data);
                        }
                    }
                }
                data.extend_from_slice(&block[..read]);
            }
        }
    }
    Ok(data)
}

/// All of standard input, up to one byte over the utilities' limit (so they refuse it),
/// or `None` when it is closed or a terminal.
pub(crate) fn read_stdin(
    context: &ExecutionContext<'_, Extensions>,
) -> std::io::Result<Option<Vec<u8>>> {
    let Some(file) = context.try_fd(OpenFiles::STDIN_FD) else {
        return Ok(None);
    };
    if file.is_terminal() {
        return Ok(None);
    }
    read_input(file, Need::All).map(Some)
}

/// Flushed at once: a child started next writes to the same handles.
pub(crate) fn write_all(
    context: &ExecutionContext<'_, Extensions>,
    stdout: &[u8],
    stderr: &str,
) -> std::io::Result<()> {
    if !stdout.is_empty() {
        let mut out = context.stdout();
        out.write_all(stdout)?;
        out.flush()?;
    }
    if !stderr.is_empty() {
        let mut err = context.stderr();
        err.write_all(stderr.as_bytes())?;
        if !stderr.ends_with('\n') {
            err.write_all(b"\n")?;
        }
        err.flush()?;
    }
    Ok(())
}

impl Builtin<Extensions> for Call<Env> {
    type Error = brush_core::Error;

    async fn execute(
        self,
        context: ExecutionContext<'_, Extensions>,
    ) -> Result<ExecutionResult, Self::Error> {
        if self.name == "printenv" {
            let (out, code) = printenv(&exported(context.shell), &self.args);
            write_all(&context, out.as_bytes(), "")?;
            return Ok(ExecutionResult::new(code));
        }
        let call = match parse_env(&self.args) {
            Ok(call) => call,
            Err(message) => {
                write_all(&context, b"", &format!("env: {message}"))?;
                return Ok(ExecutionResult::new(2));
            }
        };
        let vars = exported(context.shell);
        if call.command.is_empty() {
            let mut out = String::new();
            for (name, value) in call.apply(vars) {
                out.push_str(&format!("{name}={value}\n"));
            }
            write_all(&context, out.as_bytes(), "")?;
            return Ok(ExecutionResult::success());
        }
        let script = call.script(&vars);
        let result = context
            .shell
            .run_string(script, &SourceInfo::from("env"), &context.params)
            .await?;
        Ok(ExecutionResult::new(u8::from(result.exit_code)))
    }
}

/// The shell's exported variables with string values (what a child would get), by name.
pub(crate) fn exported(shell: &Shell<Extensions>) -> Vec<(String, String)> {
    let mut vars: Vec<(String, String)> = shell
        .env()
        .iter_exported()
        .filter_map(|(name, var)| match var.resolve_value(shell) {
            ShellValue::String(value) => Some((name.clone(), value)),
            _ => None,
        })
        .collect();
    vars.sort();
    vars
}

/// `printenv [NAME...]`: the output and the status (1 when a name is not exported).
pub(crate) fn printenv(vars: &[(String, String)], names: &[String]) -> (String, u8) {
    if names.is_empty() {
        let out = vars.iter().map(|(n, v)| format!("{n}={v}\n")).collect();
        return (out, 0);
    }
    let mut out = String::new();
    let mut code = 0;
    for name in names {
        match vars.iter().find(|(n, _)| n == name) {
            Some((_, value)) => out.push_str(&format!("{value}\n")),
            None => code = 1,
        }
    }
    (out, code)
}

/// `env [-i] [-u NAME]... [NAME=VALUE]... [COMMAND [ARG]...]`, parsed.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct EnvCall {
    clear: bool,
    unset: Vec<String>,
    set: Vec<(String, String)>,
    command: Vec<String>,
}

pub(crate) fn parse_env(args: &[String]) -> Result<EnvCall, String> {
    let mut call = EnvCall::default();
    let mut i = 0;
    while let Some(arg) = args.get(i) {
        match arg.as_str() {
            "-i" | "--ignore-environment" | "-" => call.clear = true,
            "-u" | "--unset" => {
                i += 1;
                let name = args.get(i).ok_or("option requires an argument -- 'u'")?;
                call.unset.push(name.clone());
            }
            "--" => {
                i += 1;
                break;
            }
            other => {
                if let Some(name) = other.strip_prefix("--unset=") {
                    call.unset.push(name.to_string());
                } else if let Some(name) = other.strip_prefix("-u") {
                    call.unset.push(name.to_string());
                } else if other.starts_with('-') {
                    return Err(format!("unsupported option '{other}'"));
                } else {
                    break;
                }
            }
        }
        i += 1;
    }
    while let Some((name, value)) = args.get(i).and_then(|arg| arg.split_once('=')) {
        if !is_name(name) {
            return Err(format!("cannot set '{name}': not a shell variable name"));
        }
        call.set.push((name.to_string(), value.to_string()));
        i += 1;
    }
    call.command = args[i.min(args.len())..].to_vec();
    Ok(call)
}

impl EnvCall {
    /// `vars` as the command would see them.
    fn apply(&self, vars: Vec<(String, String)>) -> Vec<(String, String)> {
        let mut vars = if self.clear { Vec::new() } else { vars };
        vars.retain(|(name, _)| !self.unset.contains(name));
        for (name, value) in &self.set {
            vars.retain(|(n, _)| n != name);
            vars.push((name.clone(), value.clone()));
        }
        vars
    }

    /// A subshell that runs the command with the changed environment, so a builtin, a
    /// function and a program all see it, and nothing leaks into the calling shell.
    pub(crate) fn script(&self, exported: &[(String, String)]) -> String {
        let mut unset: Vec<&str> = self.unset.iter().map(String::as_str).collect();
        if self.clear {
            unset.extend(exported.iter().map(|(name, _)| name.as_str()));
        }
        let mut script = String::from("(");
        if !unset.is_empty() {
            script.push_str(" unset -v");
            for name in unset {
                script.push(' ');
                script.push_str(&quote(name));
            }
            script.push(';');
        }
        // `name` is a checked identifier: a quoted one would not be an assignment.
        for (name, value) in &self.set {
            script.push_str(&format!(" export {name}={};", quote(value)));
        }
        for word in &self.command {
            script.push(' ');
            script.push_str(&quote(word));
        }
        script.push_str(" )");
        script
    }
}

fn is_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c == '_' || c.is_ascii_alphabetic())
        && chars.all(|c| c == '_' || c.is_ascii_alphanumeric())
}

/// `word` single-quoted for the shell.
pub(crate) fn quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}
