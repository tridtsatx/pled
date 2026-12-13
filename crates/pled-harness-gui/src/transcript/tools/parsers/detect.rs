//! Command-line tokenizer and renderer family detection.

use super::types::CommandKind;

/// Detects the structured renderer family from a shell command string.
pub fn detect_command(command: &str) -> CommandKind {
    let segments = split_unquoted_chains(command);
    for segment in segments.into_iter().rev() {
        let producer = split_first_pipe(&segment);
        let tokens = tokenize_shell(producer);
        let kind = classify_tokens(&tokens);
        if kind != CommandKind::Plain {
            return kind;
        }
    }
    CommandKind::Plain
}

fn classify_tokens(tokens: &[String]) -> CommandKind {
    let mut i = 0;
    while i < tokens.len() {
        let tok = tokens[i].as_str();
        if is_env_assignment(tok) || matches!(tok, "env" | "command" | "time" | "nohup") {
            i += 1;
            continue;
        }
        if tok == "nice" {
            i += if tokens.get(i + 1).is_some_and(|t| t == "-n") {
                3
            } else {
                1
            };
            continue;
        }
        if tok == "timeout" {
            i += 2;
            continue;
        }
        if matches!(tok, "uv" | "poetry") && tokens.get(i + 1).is_some_and(|t| t == "run") {
            i += 2;
            continue;
        }
        if matches!(tok, "npx" | "pnpx" | "bunx") {
            i += 1;
            continue;
        }
        break;
    }

    let Some(cmd) = tokens.get(i).map(|s| basename(s)) else {
        return CommandKind::Plain;
    };
    let rest = &tokens[i + 1..];

    match cmd {
        "cargo" => classify_cargo(rest),
        "git" => classify_git(rest),
        "pytest" | "py.test" => CommandKind::Pytest,
        "python" | "python3" => classify_python(rest),
        "vitest" | "jest" => CommandKind::JsTest,
        "pnpm" | "npm" | "yarn" | "bun" => classify_js_pkg_manager(rest),
        _ if cmd.starts_with("python3.") => classify_python(rest),
        _ => CommandKind::Plain,
    }
}

fn classify_cargo(rest: &[String]) -> CommandKind {
    let mut i = 0;
    while i < rest.len() {
        let tok = rest[i].as_str();
        if tok.starts_with('+') || matches!(tok, "--locked" | "--frozen" | "--offline") {
            i += 1;
            continue;
        }
        if matches!(
            tok,
            "-Z" | "-C" | "--manifest-path" | "--config" | "--color"
        ) {
            i += 2;
            continue;
        }
        if tok.starts_with('-') {
            i += 1;
            continue;
        }
        return match tok {
            "test" | "t" | "nextest" => CommandKind::CargoTest,
            "build" | "b" | "check" | "c" | "clippy" => CommandKind::CargoDiagnostics,
            _ => CommandKind::Plain,
        };
    }
    CommandKind::Plain
}

fn classify_git(rest: &[String]) -> CommandKind {
    let mut i = 0;
    while i < rest.len() {
        let tok = rest[i].as_str();
        if matches!(
            tok,
            "-C" | "-c" | "--git-dir" | "--work-tree" | "--namespace" | "--exec-path"
        ) {
            i += 2;
            continue;
        }
        if tok.starts_with('-') {
            i += 1;
            continue;
        }
        return match tok {
            "status" => CommandKind::GitStatus,
            "log" => CommandKind::GitLog,
            "diff" => CommandKind::GitDiff,
            _ => CommandKind::Plain,
        };
    }
    CommandKind::Plain
}

fn classify_python(rest: &[String]) -> CommandKind {
    for (idx, tok) in rest.iter().enumerate() {
        if tok == "-m" && rest.get(idx + 1).is_some_and(|m| m == "pytest") {
            return CommandKind::Pytest;
        }
    }
    CommandKind::Plain
}

fn classify_js_pkg_manager(rest: &[String]) -> CommandKind {
    let mut i = 0;
    while i < rest.len() {
        let tok = rest[i].as_str();
        if matches!(
            tok,
            "--dir" | "-C" | "--prefix" | "--filter" | "--workspace"
        ) {
            i += 2;
            continue;
        }
        if tok.starts_with('-') {
            i += 1;
            continue;
        }
        return match tok {
            "test" | "t" | "vitest" | "jest" => CommandKind::JsTest,
            "run" | "exec" => {
                if rest
                    .get(i + 1)
                    .is_some_and(|sub| matches!(sub.as_str(), "test" | "vitest" | "jest"))
                {
                    CommandKind::JsTest
                } else {
                    CommandKind::Plain
                }
            }
            _ => CommandKind::Plain,
        };
    }
    CommandKind::Plain
}

fn split_unquoted_chains(command: &str) -> Vec<String> {
    let mut segments = Vec::new();
    let mut current = String::new();
    let mut chars = command.chars().peekable();
    let mut quote: Option<char> = None;

    while let Some(ch) = chars.next() {
        if let Some(q) = quote {
            current.push(ch);
            if ch == '\\'
                && q == '"'
                && let Some(next) = chars.next()
            {
                current.push(next);
            } else if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '\'' | '"' => {
                quote = Some(ch);
                current.push(ch);
            }
            ';' => push_trimmed_segment(&mut segments, &mut current),
            '&' if chars.peek() == Some(&'&') => {
                chars.next();
                push_trimmed_segment(&mut segments, &mut current);
            }
            '|' if chars.peek() == Some(&'|') => {
                chars.next();
                push_trimmed_segment(&mut segments, &mut current);
            }
            _ => current.push(ch),
        }
    }
    push_trimmed_segment(&mut segments, &mut current);
    segments
}

fn push_trimmed_segment(out: &mut Vec<String>, current: &mut String) {
    let trimmed = current.trim();
    if !trimmed.is_empty() {
        out.push(trimmed.to_owned());
    }
    current.clear();
}

fn split_first_pipe(segment: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (ix, ch) in segment.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if let Some(q) = quote {
            if ch == '\\' && q == '"' {
                escaped = true;
            } else if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '\'' | '"' => quote = Some(ch),
            '|' => return segment[..ix].trim(),
            _ => {}
        }
    }
    segment.trim()
}

fn tokenize_shell(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut chars = input.chars();

    while let Some(ch) = chars.next() {
        if let Some(q) = quote {
            if ch == '\\' && q == '"' {
                if let Some(next) = chars.next() {
                    cur.push(next);
                }
            } else if ch == q {
                quote = None;
            } else {
                cur.push(ch);
            }
            continue;
        }
        match ch {
            '\'' | '"' => quote = Some(ch),
            c if c.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn is_env_assignment(token: &str) -> bool {
    let Some((name, _)) = token.split_once('=') else {
        return false;
    };
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn basename(cmd: &str) -> &str {
    cmd.rsplit('/').next().unwrap_or(cmd)
}
