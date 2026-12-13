//! Awk (POSIX ERE) regular expressions on top of the `regex` crate.
//!
//! The translation covers what ERE has and Rust syntax lacks or reads differently: escapes
//! (`\/`, `\b` is a backspace), bracket expressions (`[]a]`, backslashes inside), literal
//! `{` and leading repetition characters, and `.` matching a newline. The engine is
//! leftmost-first rather than POSIX leftmost-longest, which only shows on overlapping
//! alternations such as `foo|foobar`.

use std::collections::HashMap;
use std::rc::Rc;

use regex::{Regex, RegexBuilder};

/// Compiled size cap, so a hostile pattern cannot grow without bound.
const SIZE_LIMIT: usize = 4 << 20;
/// Dynamic (string) patterns kept; the cache is cleared when it fills up.
const CACHE_LIMIT: usize = 128;

pub(super) fn compile(source: &str) -> Result<Regex, String> {
    let translated = translate(source).map_err(|e| format!("{e}: /{source}/"))?;
    RegexBuilder::new(&format!("(?s){translated}"))
        .size_limit(SIZE_LIMIT)
        .build()
        .map_err(|e| {
            let text = e.to_string();
            let reason = text
                .lines()
                .last()
                .unwrap_or("")
                .trim_start_matches("error: ");
            format!("invalid regular expression /{source}/: {reason}")
        })
}

/// Cache of patterns built from strings at run time.
#[derive(Default)]
pub(super) struct RegexCache {
    map: HashMap<String, Rc<Regex>>,
}

impl RegexCache {
    pub fn get(&mut self, source: &str) -> Result<Rc<Regex>, String> {
        if let Some(re) = self.map.get(source) {
            return Ok(re.clone());
        }
        let re = Rc::new(compile(source)?);
        if self.map.len() >= CACHE_LIMIT {
            self.map.clear();
        }
        self.map.insert(source.to_string(), re.clone());
        Ok(re)
    }
}

fn translate(source: &str) -> Result<String, String> {
    let chars: Vec<char> = source.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    // Whether a repetition operator may follow (false at the start, after `(` and `|`).
    let mut atom = false;
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        match c {
            '\\' => {
                match chars.get(i) {
                    Some(&n) => {
                        i += 1;
                        escape(n, &chars, &mut i, &mut out);
                    }
                    None => out.push_str("\\\\"),
                }
                atom = true;
            }
            '[' => {
                bracket(&chars, &mut i, &mut out)?;
                atom = true;
            }
            '{' => {
                if atom && let Some(len) = interval_len(&chars[i - 1..]) {
                    out.extend(&chars[i - 1..i - 1 + len]);
                    i += len - 1;
                } else {
                    out.push_str("\\{");
                    atom = true;
                }
            }
            '}' => {
                out.push_str("\\}");
                atom = true;
            }
            '*' | '+' | '?' if !atom => {
                out.push('\\');
                out.push(c);
                atom = true;
            }
            '(' | '|' => {
                out.push(c);
                atom = false;
            }
            '*' | '+' | '?' | ')' | '.' => {
                out.push(c);
                atom = true;
            }
            '^' | '$' => out.push(c),
            _ => {
                out.push_str(&regex::escape(&c.to_string()));
                atom = true;
            }
        }
    }
    Ok(out)
}

/// Length of a valid `{n}`, `{n,}` or `{n,m}` interval at the start of `s`.
fn interval_len(s: &[char]) -> Option<usize> {
    let close = s.iter().position(|&c| c == '}')?;
    let body: String = s[1..close].iter().collect();
    let (lo, hi) = body.split_once(',').unwrap_or((&body, &body));
    let digits = |t: &str| t.chars().all(|c| c.is_ascii_digit());
    (!lo.is_empty() && digits(lo) && digits(hi)).then_some(close + 1)
}

fn escape(c: char, chars: &[char], i: &mut usize, out: &mut String) {
    match c {
        'n' => out.push_str("\\n"),
        't' => out.push_str("\\t"),
        'r' => out.push_str("\\r"),
        'f' => out.push_str("\\f"),
        'v' => out.push_str("\\v"),
        'a' => out.push_str("\\x07"),
        'b' => out.push_str("\\x08"),
        'w' | 'W' | 's' | 'S' | 'B' => {
            out.push('\\');
            out.push(c);
        }
        'y' | '<' | '>' => out.push_str("\\b"),
        '0'..='7' => {
            let mut value = c.to_digit(8).unwrap_or(0);
            for _ in 0..2 {
                match chars.get(*i).and_then(|d| d.to_digit(8)) {
                    Some(d) => {
                        value = value * 8 + d;
                        *i += 1;
                    }
                    None => break,
                }
            }
            let ch = char::from_u32(value).unwrap_or('\0');
            out.push_str(&regex::escape(&ch.to_string()));
        }
        other => out.push_str(&regex::escape(&other.to_string())),
    }
}

/// Translate the bracket expression after an already consumed `[`.
fn bracket(chars: &[char], i: &mut usize, out: &mut String) -> Result<(), String> {
    out.push('[');
    if chars.get(*i) == Some(&'^') {
        out.push('^');
        *i += 1;
    }
    if chars.get(*i) == Some(&']') {
        out.push_str("\\]");
        *i += 1;
    }
    while *i < chars.len() {
        let c = chars[*i];
        *i += 1;
        match c {
            ']' => {
                out.push(']');
                return Ok(());
            }
            '[' if chars.get(*i) == Some(&':') => {
                let close = (*i + 1..chars.len().saturating_sub(1))
                    .find(|&j| chars[j] == ':' && chars[j + 1] == ']');
                match close {
                    Some(j) => {
                        out.extend(&chars[*i - 1..j + 2]);
                        *i = j + 2;
                    }
                    None => out.push_str("\\["),
                }
            }
            '\\' => match chars.get(*i) {
                Some(&n) => {
                    *i += 1;
                    let literal = match n {
                        'n' => '\n',
                        't' => '\t',
                        'r' => '\r',
                        'f' => '\x0c',
                        'v' => '\x0b',
                        'a' => '\x07',
                        'b' => '\x08',
                        other => other,
                    };
                    push_class_char(literal, out);
                }
                None => out.push_str("\\\\"),
            },
            '-' => out.push('-'),
            other => push_class_char(other, out),
        }
    }
    Err("unterminated bracket expression".to_string())
}

fn push_class_char(c: char, out: &mut String) {
    if matches!(c, '\\' | ']' | '[' | '^' | '-' | '&' | '~') {
        out.push('\\');
    }
    out.push(c);
}
