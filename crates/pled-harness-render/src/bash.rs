//! Shell command text for display, free of any UI toolkit: a hand-written tokenizer that tags
//! slices of a command with semantic roles for theme colours, and a forgiving splitter that
//! lifts a leading `cd <dir> &&` and `NAME=value`
//! assignments off a command so they can be shown apart from the program that runs.
//!
//! Both work on whatever text exists so far: a tool call whose arguments are still streaming
//! hands over a command cut mid-word or mid-quote, and nothing here may panic or misreport on it.
//! Concatenating span texts reconstructs the input byte-for-byte.

use serde::{Deserialize, Serialize};

#[cfg(test)]
#[path = "bash_tests.rs"]
mod bash_tests;

/// Semantic roles for syntax highlighting in bash mode and bash tool cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BashRole {
    Command,
    Flag,
    String,
    Operator,
    Variable,
    Argument,
}

/// A slice of the input string tagged with a semantic bash role.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BashSpan<'a> {
    pub text: &'a str,
    pub role: BashRole,
}

/// Tokenize an input line into highlighted spans.
pub fn tokenize(line: &str) -> Vec<BashSpan<'_>> {
    let mut spans = Vec::new();
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut expecting_command = true;

    while i < len {
        let ch = line[i..].chars().next().unwrap_or(' ');

        // 1. Whitespace
        if ch.is_whitespace() {
            let start = i;
            while i < len {
                let c = line[i..].chars().next().unwrap_or(' ');
                if !c.is_whitespace() {
                    break;
                }
                i += c.len_utf8();
            }
            spans.push(BashSpan {
                text: &line[start..i],
                role: BashRole::Argument,
            });
            continue;
        }

        // 2. Operators: multi-char check first
        if line[i..].starts_with("2>&1") {
            spans.push(BashSpan {
                text: &line[i..i + 4],
                role: BashRole::Operator,
            });
            i += 4;
            continue;
        }
        if line[i..].starts_with("&&") || line[i..].starts_with("||") || line[i..].starts_with(">>")
        {
            let op = &line[i..i + 2];
            let resets_cmd = op == "&&" || op == "||";
            spans.push(BashSpan {
                text: op,
                role: BashRole::Operator,
            });
            if resets_cmd {
                expecting_command = true;
            }
            i += 2;
            continue;
        }
        if matches!(ch, '|' | ';' | '>' | '<' | '&' | '(' | ')') {
            let resets_cmd = ch == '|' || ch == ';' || ch == '(';
            spans.push(BashSpan {
                text: &line[i..i + 1],
                role: BashRole::Operator,
            });
            if resets_cmd {
                expecting_command = true;
            }
            i += 1;
            continue;
        }

        // 3. Quoted strings (single and double quotes, including unterminated trailing quote)
        if ch == '\'' {
            let start = i;
            i += 1;
            while i < len {
                if bytes[i] == b'\'' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            spans.push(BashSpan {
                text: &line[start..i],
                role: BashRole::String,
            });
            expecting_command = false;
            continue;
        }

        if ch == '"' {
            let start = i;
            i += 1;
            let mut escaped = false;
            while i < len {
                if escaped {
                    escaped = false;
                    i += 1;
                } else if bytes[i] == b'\\' {
                    escaped = true;
                    i += 1;
                } else if bytes[i] == b'"' {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            spans.push(BashSpan {
                text: &line[start..i],
                role: BashRole::String,
            });
            expecting_command = false;
            continue;
        }

        // 4. Variables ($NAME, ${NAME}) and the `$(` of a command substitution
        if ch == '$' && i + 1 < len {
            let next_ch = line[i + 1..].chars().next().unwrap_or(' ');
            if next_ch == '(' {
                spans.push(BashSpan {
                    text: &line[i..i + 2],
                    role: BashRole::Variable,
                });
                i += 2;
                // What follows the opener is a command of its own.
                expecting_command = true;
                continue;
            }
            if next_ch == '{' {
                let start = i;
                i += 2;
                while i < len {
                    if bytes[i] == b'}' {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                spans.push(BashSpan {
                    text: &line[start..i],
                    role: BashRole::Variable,
                });
                expecting_command = false;
                continue;
            } else if matches!(next_ch, '?' | '!' | '*' | '@' | '#' | '$') {
                let start = i;
                i += 1 + next_ch.len_utf8();
                spans.push(BashSpan {
                    text: &line[start..i],
                    role: BashRole::Variable,
                });
                expecting_command = false;
                continue;
            } else if next_ch.is_alphanumeric() || next_ch == '_' {
                let start = i;
                i += 1;
                while i < len {
                    let c = line[i..].chars().next().unwrap_or(' ');
                    if !c.is_alphanumeric() && c != '_' {
                        break;
                    }
                    i += c.len_utf8();
                }
                spans.push(BashSpan {
                    text: &line[start..i],
                    role: BashRole::Variable,
                });
                expecting_command = false;
                continue;
            }
        }

        // A `$` that opens no variable and no substitution is literal text. Without
        // this the word scanner below would stop on it before consuming a byte and
        // the loop would push empty spans forever.
        if ch == '$' {
            spans.push(BashSpan {
                text: &line[i..i + 1],
                role: BashRole::Argument,
            });
            i += 1;
            expecting_command = false;
            continue;
        }

        // 5. Option flags (-x, --long, -rf)
        if ch == '-' {
            let start = i;
            while i < len {
                let c = line[i..].chars().next().unwrap_or(' ');
                if c.is_whitespace()
                    || matches!(c, '|' | ';' | '>' | '<' | '&' | '"' | '\'' | '(' | ')')
                {
                    break;
                }
                i += c.len_utf8();
            }
            spans.push(BashSpan {
                text: &line[start..i],
                role: BashRole::Flag,
            });
            expecting_command = false;
            continue;
        }

        // 6. Regular word: Command or Argument. The first character is always
        // consumed — every delimiter is handled above, so a word that starts on one
        // would otherwise produce an empty span and no progress.
        let start = i;
        i += ch.len_utf8();
        while i < len {
            let c = line[i..].chars().next().unwrap_or(' ');
            if c.is_whitespace()
                || matches!(
                    c,
                    '|' | ';' | '>' | '<' | '&' | '"' | '\'' | '$' | '(' | ')'
                )
            {
                break;
            }
            i += c.len_utf8();
        }

        let role = if expecting_command {
            expecting_command = false;
            BashRole::Command
        } else {
            BashRole::Argument
        };

        spans.push(BashSpan {
            text: &line[start..i],
            role,
        });
    }

    spans
}

/// Byte offset of `span` inside `whole` (both must come from the same allocation, which
/// [`tokenize`] guarantees for its spans).
pub fn span_start(whole: &str, span: &BashSpan<'_>) -> usize {
    (span.text.as_ptr() as usize).saturating_sub(whole.as_ptr() as usize)
}

/// One `NAME=value` word in front of a program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnvAssignment<'a> {
    pub name: &'a str,
    /// The value as written, quotes included.
    pub value: &'a str,
}

/// A command line cut into what is worth showing apart: the directory it changes into first,
/// the environment it sets, and the program with its arguments.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandParts<'a> {
    /// Target of a leading `cd <path> &&`, quotes and escapes resolved.
    pub cd: Option<String>,
    /// `NAME=value` words before the program, in order.
    pub env: Vec<EnvAssignment<'a>>,
    /// The program and its arguments (the whole input when nothing was lifted off).
    pub command: &'a str,
    /// Byte offset of `command` within the input.
    pub command_start: usize,
}

/// Splits `input` for display. The scanner declines anything it cannot read with certainty
/// (a redirect in the `cd` prefix, an extra argument, a path needing expansion, an unterminated
/// quote, assignments with no program after them) and leaves it in `command` for the shell
/// to interpret; a command still streaming in therefore only ever shows less structure, never
/// wrong structure.
pub fn split_command(input: &str) -> CommandParts<'_> {
    let (cd, after_cd) = match leading_cd(input) {
        Some((path, end)) => (Some(path), end),
        None => (None, 0),
    };
    let mut at = after_cd;
    let mut env = Vec::new();
    while let Some((assignment, end)) = leading_assignment(input, at) {
        env.push(assignment);
        at = end;
    }
    let command_start = skip_blanks(input, at);
    CommandParts {
        cd,
        env,
        command: &input[command_start..],
        command_start,
    }
}

fn skip_blanks(text: &str, mut at: usize) -> usize {
    while text[at..].starts_with([' ', '\t', '\n', '\r']) {
        at += 1;
    }
    at
}

/// Characters that end a `cd` target when unquoted.
fn ends_cd_target(c: char) -> bool {
    matches!(
        c,
        ' ' | '\t' | '\n' | '\r' | '&' | '|' | ';' | '<' | '>' | '(' | ')'
    )
}

/// `cd <path> &&` at the very start: the resolved path and the offset after the `&&` (and the
/// blanks that follow it).
fn leading_cd(input: &str) -> Option<(String, usize)> {
    let rest = input.strip_prefix("cd")?;
    let mut at = 2;
    let blanks = rest.len() - rest.trim_start_matches([' ', '\t']).len();
    if blanks == 0 {
        return None;
    }
    at += blanks;
    let mut path = String::new();
    let (mut single, mut double) = (false, false);
    let mut chars = input[at..].char_indices().peekable();
    let mut stop = input.len();
    while let Some((ix, c)) = chars.next() {
        if single {
            match c {
                // A literal newline crosses the first physical line: leave it to the shell.
                '\n' | '\r' => return None,
                '\'' => single = false,
                _ => path.push(c),
            }
        } else if double {
            match c {
                '\n' | '\r' => return None,
                '\\' => match chars.peek().map(|(_, next)| *next) {
                    // A continuation crosses the first physical line: leave it to the shell.
                    Some('\n' | '\r') => return None,
                    Some(next @ ('"' | '\\' | '$' | '`')) => {
                        path.push(next);
                        chars.next();
                    }
                    _ => path.push(c),
                },
                '"' => double = false,
                _ => path.push(c),
            }
        } else if c == '\'' {
            single = true;
        } else if c == '"' {
            double = true;
        } else if c == '\\' {
            match chars.next() {
                Some((_, '\n' | '\r')) | None => return None,
                Some((_, escaped)) => path.push(escaped),
            }
        } else if ends_cd_target(c) {
            stop = at + ix;
            break;
        } else {
            path.push(c);
        }
    }
    // An unterminated quote, an empty target, or a path the shell must expand.
    if single || double || path.is_empty() || path.contains(['$', '`', '(']) {
        return None;
    }
    let after_path = skip_inline_blanks(input, stop);
    let after_and = input[after_path..].strip_prefix("&&")?;
    let end = input.len() - after_and.len();
    Some((path, skip_blanks(input, end)))
}

fn skip_inline_blanks(text: &str, mut at: usize) -> usize {
    while text[at..].starts_with([' ', '\t']) {
        at += 1;
    }
    at
}

/// One `NAME=value ` word at `from` (blanks before it are skipped), when a program follows it.
fn leading_assignment(input: &str, from: usize) -> Option<(EnvAssignment<'_>, usize)> {
    let start = skip_inline_blanks(input, from);
    let rest = &input[start..];
    let first = rest.chars().next()?;
    if !(first.is_ascii_alphabetic() || first == '_') {
        return None;
    }
    let name_len = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    if !rest[name_len..].starts_with('=') {
        return None;
    }
    let value_start = start + name_len + 1;
    let value_end = shell_word_end(input, value_start)?;
    // The assignment is only a prefix when a program (more text) follows it.
    if skip_blanks(input, value_end) >= input.len() {
        return None;
    }
    Some((
        EnvAssignment {
            name: &input[start..start + name_len],
            value: &input[value_start..value_end],
        },
        value_end,
    ))
}

/// End of the shell word starting at `start` (quotes and escapes respected); `None` when a
/// quote is still open.
fn shell_word_end(text: &str, start: usize) -> Option<usize> {
    let (mut single, mut double) = (false, false);
    let mut chars = text[start..].char_indices();
    while let Some((ix, c)) = chars.next() {
        if single {
            if matches!(c, '\n' | '\r') {
                return None;
            }
            single = c != '\'';
        } else if double {
            match c {
                '\n' | '\r' => return None,
                '\\' => {
                    if matches!(chars.next(), Some((_, '\n' | '\r'))) {
                        return None;
                    }
                }
                '"' => double = false,
                _ => {}
            }
        } else {
            match c {
                '\'' => single = true,
                '"' => double = true,
                '\\' => {
                    if matches!(chars.next(), Some((_, '\n' | '\r'))) {
                        return None;
                    }
                }
                ' ' | '\t' | '\n' | '\r' => return Some(start + ix),
                _ => {}
            }
        }
    }
    (!single && !double).then_some(text.len())
}
