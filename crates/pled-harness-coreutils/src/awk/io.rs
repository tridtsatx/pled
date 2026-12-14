//! Input sources, output streams and `getline`. Files resolve against the utility's `cwd`.
//! Commands run only through a [`Host`] (the shell around awk); without one they are refused.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use super::ast::{ARGV, Expr, GetSource, Redirect, RedirectKind, Var};
use super::commands::Commands;
use super::host::Host;
use super::interp::{Cell, Interp, RResult, Stop};
use super::lex::unescape;
use super::source::{RsMode, Source};
use super::value::Value;
use crate::MAX_OUTPUT_BYTES;
use crate::io::{read_file, resolve};

/// Open output files and `getline` files at once.
const MAX_OPEN_FILES: usize = 64;
/// Bytes a program may write to files in total.
const MAX_FILE_BYTES: u64 = 256 << 20;
/// Bytes of `/dev/stderr` output kept.
const MAX_STDERR_BYTES: usize = 1 << 20;

pub(super) const NO_COMMANDS: &str = "running commands is not supported here: no system(), `| \"cmd\"` or `\"cmd\" | getline` outside the bash tool's shell; use the shell for that";

enum Cur {
    Stdin,
    File(Source),
}

pub(super) enum GetResult {
    Line(String),
    Eof,
    Error,
}

pub(super) struct Io {
    cwd: PathBuf,
    stdin: Source,
    /// awk's standard output not yet handed over: all of it without a host.
    pub stdout: Vec<u8>,
    pub truncated: bool,
    pub stderr: String,
    /// Bytes of standard output already handed to the host, for the output limit.
    handed_over: usize,
    /// The host's standard output is a closed pipe: nothing more is written.
    stdout_closed: bool,
    host: Option<Arc<dyn Host>>,
    pub(super) cmds: Commands,
    outputs: HashMap<String, BufWriter<File>>,
    readers: HashMap<String, Source>,
    written: u64,
    cur: Option<Cur>,
    argi: usize,
    used_operand: bool,
}

impl Io {
    pub fn new(cwd: PathBuf, stdin: Option<&[u8]>, host: Option<Arc<dyn Host>>) -> Self {
        Self {
            cwd,
            stdin: Source::new(stdin.unwrap_or_default()),
            stdout: Vec::new(),
            truncated: false,
            stderr: String::new(),
            handed_over: 0,
            stdout_closed: false,
            host,
            cmds: Commands::default(),
            outputs: HashMap::new(),
            readers: HashMap::new(),
            written: 0,
            cur: None,
            argi: 1,
            used_operand: false,
        }
    }

    fn open_count(&self) -> usize {
        self.outputs.len() + self.readers.len() + self.cmds.len()
    }

    fn host(&self) -> RResult<Arc<dyn Host>> {
        self.host
            .clone()
            .ok_or_else(|| Stop::Error(NO_COMMANDS.to_string()))
    }

    /// Hands the output held back to the host, which writes it where commands write theirs.
    /// Without a host the output stays here until the run ends.
    pub fn flush_stdout(&mut self) -> RResult<()> {
        let Some(host) = &self.host else {
            return Ok(());
        };
        if self.stdout.is_empty() {
            return Ok(());
        }
        let data = std::mem::take(&mut self.stdout);
        self.handed_over += data.len();
        if self.stdout_closed {
            return Err(Stop::Exit);
        }
        match host.write_stdout(&data) {
            Ok(()) => Ok(()),
            // Like a process killed by SIGPIPE: stop, quietly.
            Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => {
                self.stdout_closed = true;
                Err(Stop::Exit)
            }
            Err(e) => Err(Stop::Error(format!(
                "write to standard output failed ({e})"
            ))),
        }
    }

    /// Everything gawk's `flush_io` flushes: standard output, then the files and pipes.
    pub fn flush_streams(&mut self) -> RResult<()> {
        self.flush_stdout()?;
        self.flush_all();
        Ok(())
    }

    pub fn write_stdout(&mut self, text: &str) -> Result<(), String> {
        if self.handed_over + self.stdout.len() + text.len() > MAX_OUTPUT_BYTES {
            self.truncated = true;
            return Err(format!("output limit of {MAX_OUTPUT_BYTES} bytes exceeded"));
        }
        self.stdout.extend_from_slice(text.as_bytes());
        Ok(())
    }

    /// Write to the file or stream `target`, opening it (truncating or appending) on first use.
    pub fn write_to(
        &mut self,
        kind: &RedirectKind,
        target: &str,
        text: &str,
    ) -> Result<(), String> {
        match target {
            "/dev/stdout" | "-" => return self.write_stdout(text),
            "/dev/stderr" => {
                match &self.host {
                    // At once, between the commands' own output.
                    Some(host) => {
                        let _ = host.write_stderr(text.as_bytes());
                    }
                    None if self.stderr.len() < MAX_STDERR_BYTES => self.stderr.push_str(text),
                    None => {}
                }
                return Ok(());
            }
            _ => {}
        }
        if !self.outputs.contains_key(target) {
            if self.open_count() >= MAX_OPEN_FILES {
                return Err("too many open files".to_string());
            }
            let path = resolve(&self.cwd, target);
            let opened = match kind {
                RedirectKind::Append => OpenOptions::new().create(true).append(true).open(&path),
                RedirectKind::Truncate | RedirectKind::Pipe => File::create(&path),
            };
            let file = opened.map_err(|e| format!("can't redirect to `{target}` ({e})"))?;
            self.outputs
                .insert(target.to_string(), BufWriter::new(file));
        }
        self.written += text.len() as u64;
        if self.written > MAX_FILE_BYTES {
            return Err(format!(
                "file output limit of {MAX_FILE_BYTES} bytes exceeded"
            ));
        }
        match self.outputs.get_mut(target) {
            Some(out) => out
                .write_all(text.as_bytes())
                .map_err(|e| format!("write to `{target}` failed ({e})")),
            None => Ok(()),
        }
    }

    pub fn read_from(&mut self, name: &str, mode: &RsMode) -> GetResult {
        if name == "-" || name == "/dev/stdin" {
            return match self.stdin.read_record(mode) {
                Some(line) => GetResult::Line(line),
                None => GetResult::Eof,
            };
        }
        if !self.readers.contains_key(name) {
            if self.open_count() >= MAX_OPEN_FILES {
                return GetResult::Error;
            }
            match read_file(&self.cwd, name) {
                Ok(data) => {
                    self.readers.insert(name.to_string(), Source::new(&data));
                }
                Err(_) => return GetResult::Error,
            }
        }
        match self.readers.get_mut(name).and_then(|s| s.read_record(mode)) {
            Some(line) => GetResult::Line(line),
            None => GetResult::Eof,
        }
    }

    /// `close(name)`: 0 when a file was open, the exit status of a command, -1 when
    /// nothing was open. Standard output is flushed first, as gawk does.
    pub fn close(&mut self, name: &str) -> RResult<f64> {
        let open = self.outputs.contains_key(name)
            || self.readers.contains_key(name)
            || self.cmds.has_writer(name)
            || self.cmds.has_reader(name);
        if !open {
            return Ok(-1.0);
        }
        self.flush_stdout()?;
        let mut status = 0.0;
        if let Some(mut out) = self.outputs.remove(name)
            && out.flush().is_err()
        {
            status = -1.0;
        }
        self.readers.remove(name);
        if let Some(code) = self.cmds.close(name) {
            status = f64::from(code);
        }
        Ok(status)
    }

    /// Hands buffered output to every file and command.
    pub fn flush_all(&mut self) {
        for out in self.outputs.values_mut() {
            let _ = out.flush();
        }
        self.cmds.flush_all();
    }

    /// `fflush(name)`: whether `name` is an open output.
    pub fn flush_named(&mut self, name: &str) -> RResult<bool> {
        match name {
            "/dev/stdout" | "-" => self.flush_stdout().map(|()| true),
            "/dev/stderr" => Ok(true),
            _ => {
                let file = self.outputs.get_mut(name).map(|out| out.flush());
                Ok(file.is_some() | self.cmds.flush(name))
            }
        }
    }

    /// Ends the run's files and commands, the last opened command first: they may write to
    /// the output on their way out, before the output awk holds back (gawk's order).
    pub fn close_all(&mut self) -> Result<(), String> {
        self.cmds.close_all();
        let mut first = Ok(());
        for (name, mut out) in self.outputs.drain() {
            if let Err(e) = out.flush()
                && first.is_ok()
            {
                first = Err(format!("write to `{name}` failed ({e})"));
            }
        }
        first
    }

    /// `print | "name"`: starts the command on first use, after handing over everything
    /// awk holds back (gawk synchronizes output before a new pipe).
    pub fn write_pipe(&mut self, name: &str, text: &str) -> RResult<()> {
        let host = self.host()?;
        if !self.cmds.has_writer(name) {
            if self.open_count() >= MAX_OPEN_FILES {
                return Err(Stop::Error("too many open files".to_string()));
            }
            self.flush_streams()?;
            let spawned = host
                .spawn_writer(name)
                .map_err(|e| Stop::Error(format!("cannot run `{name}` ({e})")))?;
            self.cmds.add_writer(name, spawned);
        }
        Ok(self.cmds.write(name, text)?)
    }

    /// `"name" | getline`: the command runs at the first call; its output is read whole.
    pub fn read_command(&mut self, name: &str, mode: &RsMode) -> RResult<GetResult> {
        let host = self.host()?;
        if !self.cmds.has_reader(name) {
            if self.open_count() >= MAX_OPEN_FILES {
                return Ok(GetResult::Error);
            }
            let spawned = host
                .spawn_reader(name)
                .map_err(|e| Stop::Error(format!("cannot run `{name}` ({e})")))?;
            if let Err(message) = self.cmds.add_reader(name, spawned) {
                self.warn(&message);
                return Ok(GetResult::Error);
            }
        }
        Ok(match self.cmds.read(name, mode) {
            Some(Some(line)) => GetResult::Line(line),
            Some(None) => GetResult::Eof,
            None => GetResult::Error,
        })
    }

    /// `system(command)`, after flushing everything (`system("")` is the way to flush).
    pub fn system(&mut self, command: &str) -> RResult<f64> {
        let host = self.host()?;
        self.flush_streams()?;
        host.run(command)
            .map(f64::from)
            .map_err(|e| Stop::Error(format!("cannot run `{command}` ({e})")))
    }

    /// A message on standard error that does not stop the run.
    fn warn(&mut self, message: &str) {
        let line = format!("awk: {message}\n");
        match &self.host {
            Some(host) => {
                let _ = host.write_stderr(line.as_bytes());
            }
            None => self.stderr.push_str(&line),
        }
    }

    pub fn skip_file(&mut self) {
        self.cur = None;
    }

    fn read_main(&mut self, mode: &RsMode) -> Option<String> {
        match self.cur.as_mut()? {
            Cur::Stdin => self.stdin.read_record(mode),
            Cur::File(source) => source.read_record(mode),
        }
    }
}

fn is_assignment(arg: &str) -> Option<(&str, &str)> {
    let (name, value) = arg.split_once('=')?;
    let mut chars = name.chars();
    let valid = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    valid.then_some((name, value))
}

impl Interp<'_> {
    pub fn rs_mode(&mut self) -> RResult<RsMode> {
        let rs = self.cfg.rs.clone();
        let mut chars = rs.chars();
        Ok(match (chars.next(), chars.next()) {
            (None, _) => RsMode::Paragraph,
            (Some('\n'), None) => RsMode::Newline,
            (Some(c), None) => RsMode::Char(c),
            _ => RsMode::Regex(self.rx.get(&rs)?),
        })
    }

    /// Set a variable from `-v name=value` or a `name=value` operand.
    pub fn assign_command_line(&mut self, name: &str, raw: &str) -> RResult<()> {
        if let Some(slot) = self.global_slot(name) {
            let value = Value::from_input(Rc::from(unescape(raw)));
            self.set_var(Var::Global(slot), value)?;
        }
        Ok(())
    }

    /// The next record of the main input (the `ARGV` files in order, or stdin).
    pub fn next_main_record(&mut self) -> RResult<Option<String>> {
        loop {
            let mode = self.rs_mode()?;
            if let Some(record) = self.io.read_main(&mode) {
                self.nr += 1.0;
                self.fnr += 1.0;
                return Ok(Some(record));
            }
            self.io.cur = None;
            if !self.open_next_input()? {
                return Ok(None);
            }
        }
    }

    fn open_next_input(&mut self) -> RResult<bool> {
        loop {
            if self.io.argi >= self.arg_count() {
                if self.io.used_operand {
                    return Ok(false);
                }
                self.io.used_operand = true;
                self.io.cur = Some(Cur::Stdin);
                return Ok(true);
            }
            let index = self.io.argi;
            self.io.argi += 1;
            let arg = match &self.globals[ARGV] {
                Cell::Arr(a) => a.borrow().get(&index.to_string()).map(|v| v.to_str("%.6g")),
                Cell::Val(_) => None,
            };
            let Some(arg) = arg.filter(|a| !a.is_empty()) else {
                continue;
            };
            if let Some((name, value)) = is_assignment(&arg) {
                self.assign_command_line(name, value)?;
                continue;
            }
            self.io.used_operand = true;
            self.fill_filename(&arg);
            self.fnr = 0.0;
            if &*arg == "-" {
                self.io.cur = Some(Cur::Stdin);
                return Ok(true);
            }
            match read_file(&self.io.cwd, &arg) {
                Ok(data) => {
                    self.io.cur = Some(Cur::File(Source::new(&data)));
                    return Ok(true);
                }
                Err(e) => {
                    self.io
                        .stderr
                        .push_str(&format!("awk: cannot open `{arg}` ({e})\n"));
                    self.exit_code = 2;
                }
            }
        }
    }

    pub fn eval_getline(&mut self, source: &GetSource, target: Option<&Expr>) -> RResult<Value> {
        let line = match source {
            GetSource::Main => match self.next_main_record()? {
                Some(line) => line,
                None => return Ok(Value::Num(0.0)),
            },
            GetSource::File(name) => {
                let name = self.eval(name)?;
                let name = self.to_s(&name);
                let mode = self.rs_mode()?;
                match self.io.read_from(&name, &mode) {
                    GetResult::Line(line) => line,
                    GetResult::Eof => return Ok(Value::Num(0.0)),
                    GetResult::Error => return Ok(Value::Num(-1.0)),
                }
            }
            GetSource::Command(command) => {
                let command = self.eval(command)?;
                let command = self.to_s(&command);
                let mode = self.rs_mode()?;
                match self.io.read_command(&command, &mode)? {
                    GetResult::Line(line) => line,
                    GetResult::Eof => return Ok(Value::Num(0.0)),
                    GetResult::Error => return Ok(Value::Num(-1.0)),
                }
            }
        };
        match target {
            Some(t) => self.assign_to(t, Value::from_input(Rc::from(line)))?,
            None => self.rec.set(Rc::from(line), &self.cfg),
        }
        Ok(Value::Num(1.0))
    }

    /// Send `text` to stdout, or to the redirection target of a `print`/`printf`.
    pub fn emit(&mut self, redirect: Option<&Redirect>, text: &str) -> RResult<()> {
        let Some(redirect) = redirect else {
            return Ok(self.io.write_stdout(text)?);
        };
        let target = self.eval(&redirect.target)?;
        let target = self.to_s(&target);
        if let RedirectKind::Pipe = redirect.kind {
            return self.io.write_pipe(&target, text);
        }
        Ok(self.io.write_to(&redirect.kind, &target, text)?)
    }
}
