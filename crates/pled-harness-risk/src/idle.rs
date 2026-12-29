//! Deterministic classifier for shell commands that do no real work: pure
//! no-ops (`echo`, `true`, `printf`, comments), sleeps/waits (`sleep`,
//! `read -t`, loopback `ping`, `timeout /t`, `Start-Sleep`), and status probes
//! (`ps`, `pgrep`, `pidof`, `jobs`, plain `date`).
//!
//! Conservative on purpose: anything with dynamic expansion (`$VAR`, globs,
//! `~`, `$((…))`), file-writing redirects, stdin reads, assignments, shebang
//! scripts, unparseable grammar, or non-helper programs is classified as
//! [`ShellIdleKind::Work`].

#[cfg(test)]
#[path = "idle_tests.rs"]
mod idle_tests;

use crate::Platform;
use crate::paths::is_safe_redirect_sink_on;
use crate::shell::{self, SimpleCommand};
use crate::tokenize::Token;
use crate::wrappers::{self, Inner};

/// Maximum recursion depth when unwrapping shells or transparent wrappers.
const MAX_DEPTH: usize = 4;

/// High-level classification of a shell command for anti-poll / anti-spin guards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellIdleKind {
    /// Real work (or too dynamic/opaque to call idle).
    Work,
    /// Pure no-op output/constants (`echo w`, `true`, `:`, `# comment`).
    Noop,
    /// Blocking wait / sleep (`sleep 10`, `read -t 5`, loopback `ping -c 5 127.0.0.1`).
    SleepWait,
    /// Process/clock status probe (`pgrep`, `ps`, `pidof`, `jobs`, plain `date`).
    StatusWatch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CmdClass {
    Work,
    Noop,
    Sleep,
    Probe,
    WatchHelper,
}

/// Classify `command` on the host platform.
pub fn classify_shell_idle(command: &str) -> ShellIdleKind {
    classify_shell_idle_on(Platform::host(), command)
}

/// Classify `command` for `platform`.
pub fn classify_shell_idle_on(platform: Platform, command: &str) -> ShellIdleKind {
    classify_depth(platform, command, 0)
}

fn classify_depth(platform: Platform, command: &str, depth: usize) -> ShellIdleKind {
    if depth > MAX_DEPTH {
        return ShellIdleKind::Work;
    }
    let trimmed = command.trim();
    if trimmed.is_empty() || trimmed.starts_with("#!") {
        return ShellIdleKind::Work;
    }
    let script = shell::parse(command);
    if !script.unresolved.is_empty() {
        return ShellIdleKind::Work;
    }
    if script.commands.is_empty() {
        return if trimmed.starts_with('#') {
            ShellIdleKind::Noop
        } else {
            ShellIdleKind::Work
        };
    }

    let mut has_sleep = false;
    let mut has_probe = false;
    let mut has_helper = false;
    for cmd in &script.commands {
        match classify_simple(platform, cmd, depth) {
            CmdClass::Work => return ShellIdleKind::Work,
            CmdClass::Sleep => has_sleep = true,
            CmdClass::Probe => has_probe = true,
            CmdClass::WatchHelper => has_helper = true,
            CmdClass::Noop => {}
        }
    }

    if has_sleep {
        ShellIdleKind::SleepWait
    } else if has_probe {
        ShellIdleKind::StatusWatch
    } else if !has_helper && !has_dynamic_expansion(command) {
        ShellIdleKind::Noop
    } else {
        ShellIdleKind::Work
    }
}

fn classify_simple(platform: Platform, cmd: &SimpleCommand, depth: usize) -> CmdClass {
    if !cmd.assignments.is_empty() || cmd.words.is_empty() {
        return CmdClass::Work;
    }
    for redir in &cmd.redirects {
        if redir.reads_stdin() {
            return CmdClass::Work;
        }
        if redir.writes()
            && !redir
                .target
                .as_ref()
                .is_some_and(|target| is_safe_redirect_sink_on(platform, &target.text))
        {
            return CmdClass::Work;
        }
    }
    classify_words(platform, &cmd.words, depth)
}

fn classify_words(platform: Platform, words: &[Token], depth: usize) -> CmdClass {
    if depth > MAX_DEPTH {
        return CmdClass::Work;
    }
    let Some(program) = words.first() else {
        return CmdClass::Work;
    };
    let name = program.command_name(platform);
    let args = &words[1..];

    if wrappers::SHELLS.contains(&name.as_str()) {
        let Some(script) = shell_c_script(args) else {
            return CmdClass::Work;
        };
        return match classify_depth(platform, script, depth + 1) {
            ShellIdleKind::Work => CmdClass::Work,
            ShellIdleKind::Noop => CmdClass::Noop,
            ShellIdleKind::SleepWait => CmdClass::Sleep,
            ShellIdleKind::StatusWatch => CmdClass::Probe,
        };
    }

    if name == "timeout" {
        if platform.is_windows() && args.iter().any(|w| w.text.eq_ignore_ascii_case("/t")) {
            return CmdClass::Sleep;
        }
        let Some(unwrapped) = wrappers::unwrap_on(platform, words) else {
            return CmdClass::Work;
        };
        return match unwrapped.inner {
            Inner::Argv(rest) if !rest.is_empty() => {
                if is_timeout_sleep_target(platform, rest) {
                    CmdClass::Sleep
                } else {
                    classify_words(platform, rest, depth + 1)
                }
            }
            Inner::Argv(_)
            | Inner::Scripts(_)
            | Inner::Payloads(_)
            | Inner::Nothing
            | Inner::Opaque(_)
            | Inner::Unknown(_) => CmdClass::Work,
        };
    }

    if matches!(
        name.as_str(),
        "env" | "command" | "builtin" | "exec" | "nice" | "ionice" | "time" | "stdbuf" | "nohup"
    ) {
        let Some(unwrapped) = wrappers::unwrap_on(platform, words) else {
            return CmdClass::Work;
        };
        if !unwrapped.writes.is_empty() {
            return CmdClass::Work;
        }
        if name == "env" && wrappers::substitutes_at_runtime(words) {
            return CmdClass::Work;
        }
        return match unwrapped.inner {
            Inner::Argv(rest) if !rest.is_empty() => classify_words(platform, rest, depth + 1),
            Inner::Argv(_)
            | Inner::Scripts(_)
            | Inner::Payloads(_)
            | Inner::Nothing
            | Inner::Opaque(_)
            | Inner::Unknown(_) => CmdClass::Work,
        };
    }

    if platform.is_windows()
        && let Some(unwrapped) = wrappers::unwrap_on(platform, words)
        && let Inner::Payloads(payloads) = unwrapped.inner
    {
        if payloads.is_empty() {
            return CmdClass::Work;
        }
        let mut has_sleep = false;
        let mut has_probe = false;
        for payload in payloads {
            match classify_depth(payload.platform, &payload.source, depth + 1) {
                ShellIdleKind::Work => return CmdClass::Work,
                ShellIdleKind::SleepWait => has_sleep = true,
                ShellIdleKind::StatusWatch => has_probe = true,
                ShellIdleKind::Noop => {}
            }
        }
        return if has_sleep {
            CmdClass::Sleep
        } else if has_probe {
            CmdClass::Probe
        } else {
            CmdClass::Noop
        };
    }

    match name.as_str() {
        "echo" | "printf" | "true" | "false" | ":" => CmdClass::Noop,
        "rem" if platform.is_windows() => CmdClass::Noop,
        "sleep" => CmdClass::Sleep,
        "start-sleep" if platform.is_windows() => CmdClass::Sleep,
        "read" if has_read_timeout(args) => CmdClass::Sleep,
        "ping" if is_loopback_counted_ping(platform, args) => CmdClass::Sleep,
        "pgrep" | "pidof" | "ps" | "jobs" => CmdClass::Probe,
        "date" if !has_date_modifier_flag(args) => CmdClass::Probe,
        "tail" if !has_tail_follow_flag(args) => CmdClass::WatchHelper,
        "head" | "cat" | "ls" | "wc" | "stat" | "grep" | "egrep" | "fgrep" | "test" | "["
        | "cut" | "tr" => CmdClass::WatchHelper,
        _ => CmdClass::Work,
    }
}

/// Extract the script string from a POSIX shell invocation only when `-c` or
/// `--command` is present; plain `bash script.sh` returns `None`.
fn shell_c_script(args: &[Token]) -> Option<&str> {
    let mut saw_c = false;
    let mut index = 0;
    while let Some(word) = args.get(index) {
        let text = word.text.as_str();
        if text == "--" {
            index += 1;
            break;
        }
        if text == "-o" || text == "+o" {
            index += 2;
            continue;
        }
        if let Some(script) = text.strip_prefix("--command=") {
            return Some(script);
        }
        if text == "--command" {
            return args.get(index + 1).map(|t| t.text.as_str());
        }
        if text.starts_with("--") {
            index += 1;
            continue;
        }
        if let Some(bundle) = text.strip_prefix('-').filter(|b| !b.is_empty()) {
            if bundle.contains('c') {
                saw_c = true;
            }
            index += 1;
            continue;
        }
        if text.starts_with('+') && text.len() > 1 {
            index += 1;
            continue;
        }
        break;
    }
    if !saw_c {
        return None;
    }
    args.get(index).map(|t| t.text.as_str())
}

/// `timeout N <target>` idioms that just wait: `sleep ...`, `tail -f /dev/null`,
/// or `cat` reading nothing / `/dev/null`.
fn is_timeout_sleep_target(platform: Platform, rest: &[Token]) -> bool {
    let Some(first) = rest.first() else {
        return false;
    };
    let name = first.command_name(platform);
    let args = &rest[1..];
    match name.as_str() {
        "sleep" => true,
        "tail" => has_tail_follow_flag(args) && tail_paths_are_dev_null(args),
        "cat" => {
            let mut after_dd = false;
            let mut any_other = false;
            for arg in args {
                if !after_dd && arg.text == "--" {
                    after_dd = true;
                    continue;
                }
                if !after_dd && arg.text.starts_with('-') && arg.text.len() > 1 {
                    continue;
                }
                if arg.text != "/dev/null" {
                    any_other = true;
                    break;
                }
            }
            !any_other
        }
        _ => false,
    }
}

fn tail_paths_are_dev_null(args: &[Token]) -> bool {
    let mut after_dd = false;
    let mut skip_next = false;
    let mut saw_dev_null = false;
    for arg in args {
        if skip_next {
            skip_next = false;
            continue;
        }
        let text = arg.text.as_str();
        if !after_dd {
            if text == "--" {
                after_dd = true;
                continue;
            }
            if matches!(
                text,
                "-n" | "-c" | "-s" | "--lines" | "--bytes" | "--sleep-interval" | "--pid"
            ) {
                skip_next = true;
                continue;
            }
            if text.starts_with('-') && text.len() > 1 {
                continue;
            }
        }
        if text == "/dev/null" {
            saw_dev_null = true;
        } else {
            return false;
        }
    }
    saw_dev_null
}

fn has_tail_follow_flag(args: &[Token]) -> bool {
    for arg in args {
        let text = arg.text.as_str();
        if text == "--" {
            break;
        }
        if text == "--follow" || text.starts_with("--follow=") {
            return true;
        }
        if text.starts_with("--") {
            continue;
        }
        if let Some(bundle) = text.strip_prefix('-').filter(|b| !b.is_empty())
            && (bundle.contains('f') || bundle.contains('F'))
        {
            return true;
        }
    }
    false
}

fn has_read_timeout(args: &[Token]) -> bool {
    for arg in args {
        let text = arg.text.as_str();
        if text == "--" {
            break;
        }
        if text == "-t" || text == "--timeout" || text.starts_with("--timeout=") {
            return true;
        }
        if text.starts_with("--") {
            continue;
        }
        if let Some(bundle) = text.strip_prefix('-').filter(|b| !b.is_empty())
            && bundle.contains('t')
        {
            return true;
        }
    }
    false
}

fn has_date_modifier_flag(args: &[Token]) -> bool {
    for arg in args {
        let text = arg.text.as_str();
        if text == "--" {
            break;
        }
        if matches!(text, "--set" | "--date" | "--reference" | "--file")
            || text.starts_with("--set=")
            || text.starts_with("--date=")
            || text.starts_with("--reference=")
            || text.starts_with("--file=")
        {
            return true;
        }
        if text.starts_with("--") {
            continue;
        }
        if let Some(bundle) = text.strip_prefix('-').filter(|b| !b.is_empty())
            && bundle.chars().any(|c| matches!(c, 's' | 'd' | 'r' | 'f'))
        {
            return true;
        }
    }
    false
}

fn is_loopback_counted_ping(platform: Platform, args: &[Token]) -> bool {
    let mut has_count = false;
    let mut hosts = Vec::new();
    let mut after_dd = false;
    let mut index = 0;
    while let Some(arg) = args.get(index) {
        let text = arg.text.as_str();
        index += 1;
        if !after_dd {
            if text == "--" {
                after_dd = true;
                continue;
            }
            if text == "-c"
                || text == "-n"
                || (platform.is_windows() && text.eq_ignore_ascii_case("/n"))
            {
                has_count = true;
                index += 1;
                continue;
            }
            if text == "--count" {
                has_count = true;
                index += 1;
                continue;
            }
            if text.starts_with("--count=") {
                has_count = true;
                continue;
            }
            if let Some(rest) = text
                .strip_prefix("-c")
                .or_else(|| text.strip_prefix("-n"))
                .filter(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_digit()))
            {
                let _ = rest;
                has_count = true;
                continue;
            }
            if platform.is_windows()
                && text.len() > 2
                && text[..2].eq_ignore_ascii_case("/n")
                && text[2..].bytes().all(|b| b.is_ascii_digit())
            {
                has_count = true;
                continue;
            }
            if matches!(
                text,
                "-i" | "-w" | "-W" | "-s" | "-t" | "-I" | "-p" | "-m" | "-M" | "-Q" | "-S" | "-T"
            ) || (platform.is_windows()
                && (text.eq_ignore_ascii_case("/w")
                    || text.eq_ignore_ascii_case("/l")
                    || text.eq_ignore_ascii_case("/i")
                    || text.eq_ignore_ascii_case("/s")
                    || text.eq_ignore_ascii_case("/r")))
            {
                index += 1;
                continue;
            }
            if (text.starts_with('-') && text.len() > 1)
                || (platform.is_windows() && text.starts_with('/') && text.len() > 1)
            {
                continue;
            }
        }
        hosts.push(text);
    }
    has_count
        && !hosts.is_empty()
        && hosts
            .iter()
            .all(|h| matches!(*h, "127.0.0.1" | "localhost" | "::1"))
}

/// Raw POSIX quote-aware scan for dynamic shell expansions (variables,
/// arithmetic, globs, tilde) inside commands already known to be all-`Noop`.
/// Command substitutions (`$(...)` and `` `...` ``) are scanned recursively
/// rather than rejected outright, since their inner commands were already
/// classified through `shell::parse`.
fn has_dynamic_expansion(src: &str) -> bool {
    scan_unquoted(src.as_bytes(), &mut 0, false)
}

fn is_var_start(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'{' | b'_' | b'?' | b'$' | b'*' | b'@' | b'#' | b'-' | b'!'
        )
}

fn is_word_boundary(b: u8) -> bool {
    matches!(
        b,
        b' ' | b'\t' | b'\r' | b'\n' | b';' | b'&' | b'|' | b'(' | b')'
    )
}

fn scan_unquoted(bytes: &[u8], pos: &mut usize, stop_at_paren: bool) -> bool {
    let mut paren_depth = 0usize;
    let mut word_start = true;
    while *pos < bytes.len() {
        let b = bytes[*pos];
        match b {
            b'\\' => {
                *pos = (*pos + 2).min(bytes.len());
                word_start = false;
            }
            b'\'' => {
                *pos += 1;
                while *pos < bytes.len() && bytes[*pos] != b'\'' {
                    *pos += 1;
                }
                if *pos < bytes.len() {
                    *pos += 1;
                }
                word_start = false;
            }
            b'"' => {
                *pos += 1;
                if scan_double_quoted(bytes, pos) {
                    return true;
                }
                word_start = false;
            }
            b'#' if word_start => {
                while *pos < bytes.len() && bytes[*pos] != b'\n' {
                    *pos += 1;
                }
                word_start = true;
            }
            b'$' => {
                if bytes.get(*pos + 1) == Some(&b'(') {
                    if bytes.get(*pos + 2) == Some(&b'(') {
                        return true;
                    }
                    *pos += 2;
                    if scan_unquoted(bytes, pos, true) {
                        return true;
                    }
                    word_start = false;
                } else if bytes.get(*pos + 1).is_some_and(|next| is_var_start(*next)) {
                    return true;
                } else {
                    *pos += 1;
                    word_start = false;
                }
            }
            b'`' => {
                *pos += 1;
                if scan_backtick(bytes, pos) {
                    return true;
                }
                word_start = false;
            }
            b'*' | b'?' | b'[' => return true,
            b'~' if word_start => return true,
            b'(' if stop_at_paren => {
                paren_depth += 1;
                *pos += 1;
                word_start = true;
            }
            b')' if stop_at_paren => {
                *pos += 1;
                if paren_depth == 0 {
                    return false;
                }
                paren_depth -= 1;
                word_start = true;
            }
            _ => {
                word_start = is_word_boundary(b);
                *pos += 1;
            }
        }
    }
    false
}

fn scan_double_quoted(bytes: &[u8], pos: &mut usize) -> bool {
    while *pos < bytes.len() {
        match bytes[*pos] {
            b'\\' => {
                if bytes
                    .get(*pos + 1)
                    .is_some_and(|next| matches!(*next, b'"' | b'\\' | b'$' | b'`' | b'\n'))
                {
                    *pos = (*pos + 2).min(bytes.len());
                } else {
                    *pos += 1;
                }
            }
            b'"' => {
                *pos += 1;
                return false;
            }
            b'$' => {
                if bytes.get(*pos + 1) == Some(&b'(') {
                    if bytes.get(*pos + 2) == Some(&b'(') {
                        return true;
                    }
                    *pos += 2;
                    if scan_unquoted(bytes, pos, true) {
                        return true;
                    }
                } else if bytes.get(*pos + 1).is_some_and(|next| is_var_start(*next)) {
                    return true;
                } else {
                    *pos += 1;
                }
            }
            b'`' => {
                *pos += 1;
                if scan_backtick(bytes, pos) {
                    return true;
                }
            }
            _ => *pos += 1,
        }
    }
    false
}

fn scan_backtick(bytes: &[u8], pos: &mut usize) -> bool {
    let mut inner = Vec::new();
    while *pos < bytes.len() {
        match bytes[*pos] {
            b'\\' => {
                if let Some(&next) = bytes.get(*pos + 1) {
                    if matches!(next, b'`' | b'$' | b'\\') {
                        inner.push(next);
                    } else {
                        inner.push(b'\\');
                        inner.push(next);
                    }
                    *pos += 2;
                } else {
                    *pos += 1;
                }
            }
            b'`' => {
                *pos += 1;
                break;
            }
            b => {
                inner.push(b);
                *pos += 1;
            }
        }
    }
    scan_unquoted(&inner, &mut 0, false)
}
