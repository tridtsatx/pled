//! The script half of `sed`: commands, addresses, the parser and `s` substitution.
//!
//! Commands: `s/re/repl/[gpI][N]`, `y/src/dst/`, `p`, `d`, with line, `$`, `/re/` and
//! `N,M` addresses (and `!`). Commands separate with `;`, newlines or repeated `-e`.

use std::collections::HashMap;

use crate::UtilError;
use crate::re::{Flavor, Re, Syntax, next_boundary};

enum Bound {
    Line(usize),
    Last,
    Re(Re),
}

impl Bound {
    fn hit(&self, n: usize, last: bool, line: &str) -> Result<bool, UtilError> {
        Ok(match self {
            Bound::Line(m) => n == *m,
            Bound::Last => last,
            Bound::Re(re) => re.is_match(line)?,
        })
    }

    fn ends(&self, n: usize, last: bool, line: &str) -> Result<bool, UtilError> {
        Ok(match self {
            Bound::Line(m) => n >= *m,
            Bound::Last => last,
            Bound::Re(re) => re.is_match(line)?,
        })
    }
}

enum Addr {
    All,
    One(Bound),
    Range(Bound, Bound),
}

pub(crate) enum Part {
    Lit(String),
    Group(usize),
}

pub(crate) enum Op {
    Print,
    Delete,
    Subst {
        re: Re,
        repl: Vec<Part>,
        global: bool,
        /// Replace the Nth match (and, with `global`, every one after it).
        nth: usize,
        print: bool,
    },
    Translate(HashMap<char, char>),
}

pub(crate) struct Cmd {
    addr: Addr,
    negate: bool,
    pub(crate) op: Op,
    active: bool,
}

impl Cmd {
    pub(crate) fn reset(&mut self) {
        self.active = false;
    }

    pub(crate) fn selects(&mut self, n: usize, last: bool, line: &str) -> Result<bool, UtilError> {
        let hit = match &self.addr {
            Addr::All => true,
            Addr::One(b) => b.hit(n, last, line)?,
            Addr::Range(a, b) => {
                if self.active {
                    if b.ends(n, last, line)? {
                        self.active = false;
                    }
                    true
                } else if a.hit(n, last, line)? {
                    self.active = match b {
                        Bound::Line(m) => *m > n,
                        Bound::Last => !last,
                        Bound::Re(_) => true,
                    };
                    true
                } else {
                    false
                }
            }
        };
        Ok(hit != self.negate)
    }
}

struct Builder {
    ere: bool,
}

impl Builder {
    fn regex(&self, pattern: &str, ci: bool) -> Result<Re, UtilError> {
        if pattern.is_empty() {
            return Err(UtilError::usage("an empty regex is not supported"));
        }
        let syntax = if self.ere {
            Syntax::Extended
        } else {
            Syntax::Basic
        };
        Re::new(pattern, Flavor::new(syntax).ignore_case(ci).sed())
    }
}

struct Cur {
    chars: Vec<char>,
    pos: usize,
}

impl Cur {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek();
        if c.is_some() {
            self.pos += 1;
        }
        c
    }

    fn skip_blanks(&mut self) {
        while matches!(self.peek(), Some(' ') | Some('\t')) {
            self.pos += 1;
        }
    }

    /// Read up to an unescaped `delim`; `\delim` becomes `delim`, other escapes are kept.
    fn delimited(&mut self, delim: char) -> Result<String, UtilError> {
        let mut out = String::new();
        loop {
            match self.bump() {
                None => return Err(UtilError::usage("unterminated `s` command or address")),
                Some(c) if c == delim => return Ok(out),
                Some('\\') => match self.bump() {
                    Some(n) if n == delim => out.push(n),
                    Some(n) => {
                        out.push('\\');
                        out.push(n);
                    }
                    None => return Err(UtilError::usage("trailing backslash")),
                },
                Some(c) => out.push(c),
            }
        }
    }

    fn number(&mut self) -> Option<usize> {
        let start = self.pos;
        while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
            self.pos += 1;
        }
        let digits: String = self.chars[start..self.pos].iter().collect();
        digits.parse().ok()
    }
}

fn parse_bound(cur: &mut Cur, b: &Builder) -> Result<Option<Bound>, UtilError> {
    match cur.peek() {
        Some(c) if c.is_ascii_digit() => match cur.number() {
            Some(0) => Err(UtilError::usage("line numbers start at 1")),
            Some(n) => Ok(Some(Bound::Line(n))),
            None => Err(UtilError::usage("invalid line number")),
        },
        Some('$') => {
            cur.bump();
            Ok(Some(Bound::Last))
        }
        Some('/') => {
            cur.bump();
            let pattern = cur.delimited('/')?;
            Ok(Some(Bound::Re(b.regex(&pattern, false)?)))
        }
        _ => Ok(None),
    }
}

fn parse_replacement(raw: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut lit = String::new();
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        match c {
            '&' => {
                if !lit.is_empty() {
                    parts.push(Part::Lit(std::mem::take(&mut lit)));
                }
                parts.push(Part::Group(0));
            }
            '\\' => match chars.next() {
                Some(d) if d.is_ascii_digit() => {
                    if !lit.is_empty() {
                        parts.push(Part::Lit(std::mem::take(&mut lit)));
                    }
                    parts.push(Part::Group(d as usize - '0' as usize));
                }
                Some('n') => lit.push('\n'),
                Some('t') => lit.push('\t'),
                Some(other) => lit.push(other),
                None => lit.push('\\'),
            },
            other => lit.push(other),
        }
    }
    if !lit.is_empty() {
        parts.push(Part::Lit(lit));
    }
    parts
}

pub(crate) fn parse_script(script: &str, ere: bool) -> Result<Vec<Cmd>, UtilError> {
    let b = Builder { ere };
    let mut cur = Cur {
        chars: script.chars().collect(),
        pos: 0,
    };
    let mut cmds = Vec::new();
    loop {
        while matches!(cur.peek(), Some(' ') | Some('\t') | Some('\n') | Some(';')) {
            cur.bump();
        }
        if cur.peek().is_none() {
            break;
        }
        let addr = match parse_bound(&mut cur, &b)? {
            None => Addr::All,
            Some(first) => {
                if cur.peek() == Some(',') {
                    cur.bump();
                    match parse_bound(&mut cur, &b)? {
                        Some(second) => Addr::Range(first, second),
                        None => return Err(UtilError::usage("missing second address after `,`")),
                    }
                } else {
                    Addr::One(first)
                }
            }
        };
        cur.skip_blanks();
        let negate = cur.peek() == Some('!');
        if negate {
            cur.bump();
            cur.skip_blanks();
        }
        let op = match cur.bump() {
            Some('p') => Op::Print,
            Some('d') => Op::Delete,
            Some('s') => parse_subst(&mut cur, &b)?,
            Some('y') => parse_translate(&mut cur)?,
            Some(other) => {
                return Err(UtilError::usage(format!(
                    "unsupported sed command `{other}` (supported: s, y, p, d)"
                )));
            }
            None => return Err(UtilError::usage("missing command")),
        };
        cur.skip_blanks();
        match cur.peek() {
            None | Some(';') | Some('\n') => {}
            Some(other) => {
                return Err(UtilError::usage(format!(
                    "unexpected `{other}` after command"
                )));
            }
        }
        cmds.push(Cmd {
            addr,
            negate,
            op,
            active: false,
        });
    }
    Ok(cmds)
}

fn delimiter(cur: &mut Cur, command: char) -> Result<char, UtilError> {
    let delim = cur
        .bump()
        .ok_or_else(|| UtilError::usage(format!("missing `{command}` delimiter")))?;
    if delim.is_alphanumeric() || matches!(delim, '\\' | '\n' | '&' | ' ') {
        return Err(UtilError::usage(format!(
            "invalid `{command}` delimiter `{delim}`"
        )));
    }
    Ok(delim)
}

fn parse_subst(cur: &mut Cur, b: &Builder) -> Result<Op, UtilError> {
    let delim = delimiter(cur, 's')?;
    let pattern = cur.delimited(delim)?;
    let replacement = cur.delimited(delim)?;
    let (mut global, mut print, mut ci) = (false, false, false);
    let mut nth: Option<usize> = None;
    while let Some(flag) = cur.peek() {
        match flag {
            'g' => global = true,
            'p' => print = true,
            'I' | 'i' => ci = true,
            '0'..='9' => {
                let n = cur.number().unwrap_or(0);
                if n == 0 {
                    return Err(UtilError::usage(
                        "number option to `s` command may not be zero",
                    ));
                }
                nth = Some(n);
                continue;
            }
            ' ' | '\t' | ';' | '\n' => break,
            other => {
                return Err(UtilError::usage(format!(
                    "unsupported `s` flag `{other}` (supported: g, p, I, N)"
                )));
            }
        }
        cur.bump();
    }
    let re = b.regex(&pattern, ci)?;
    let repl = parse_replacement(&replacement);
    for part in &repl {
        if let Part::Group(n) = part
            && *n >= re.group_count()
        {
            return Err(UtilError::usage(format!(
                "invalid reference \\{n} on `s` command's RHS"
            )));
        }
    }
    Ok(Op::Subst {
        re,
        repl,
        global,
        nth: nth.unwrap_or(1),
        print,
    })
}

/// `y/src/dst/`: `\\`, `\n` and the escaped delimiter are the only escapes.
fn parse_translate(cur: &mut Cur) -> Result<Op, UtilError> {
    let delim = delimiter(cur, 'y')?;
    let from = unescape_y(&cur.delimited(delim)?);
    let to = unescape_y(&cur.delimited(delim)?);
    if from.len() != to.len() {
        return Err(UtilError::usage(
            "strings for `y` command are different lengths",
        ));
    }
    Ok(Op::Translate(from.into_iter().zip(to).collect()))
}

fn unescape_y(raw: &str) -> Vec<char> {
    let mut out = Vec::new();
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('\\') | None => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
        }
    }
    out
}

pub(crate) fn translate(map: &HashMap<char, char>, text: &str) -> String {
    text.chars().map(|c| *map.get(&c).unwrap_or(&c)).collect()
}

/// Apply an `s` command to `text`; `None` when nothing was replaced.
pub(crate) fn substitute(
    re: &Re,
    repl: &[Part],
    global: bool,
    nth: usize,
    text: &str,
) -> Result<Option<String>, UtilError> {
    let mut out = String::new();
    let (mut last, mut pos, mut count) = (0usize, 0usize, 0usize);
    let mut prev_end: Option<usize> = None;
    let mut any = false;
    while pos <= text.len() {
        let Some(caps) = re.captures_at(text, pos)? else {
            break;
        };
        let Some((start, end)) = caps.first().copied().flatten() else {
            break;
        };
        // An empty match right after the previous match is not a new match.
        if start == end && prev_end == Some(start) {
            pos = next_boundary(text, start);
            continue;
        }
        count += 1;
        prev_end = Some(end);
        if count >= nth {
            any = true;
            out.push_str(&text[last..start]);
            for part in repl {
                match part {
                    Part::Lit(s) => out.push_str(s),
                    Part::Group(i) => {
                        if let Some(Some((s, e))) = caps.get(*i) {
                            out.push_str(&text[*s..*e]);
                        }
                    }
                }
            }
            last = end;
            if !global {
                break;
            }
        }
        pos = if end > start {
            end
        } else {
            next_boundary(text, end)
        };
    }
    if !any {
        return Ok(None);
    }
    out.push_str(&text[last..]);
    Ok(Some(out))
}
