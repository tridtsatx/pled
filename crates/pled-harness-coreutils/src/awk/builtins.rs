//! Built-in functions.

use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use regex::{Captures, Regex};

use super::ast::{Expr, RLENGTH, RSTART, Var};
use super::interp::{Interp, MAX_STRING, RResult, Stop};
use super::lex::Builtin;
use super::record::{split_fields, split_regex};
use super::value::Value;

enum Which {
    First,
    All,
    Nth(usize),
}

fn expect_args(name: &str, args: &[Expr], min: usize, max: usize) -> RResult<()> {
    if args.len() < min || args.len() > max {
        return Err(Stop::Error(format!("wrong number of arguments to {name}")));
    }
    Ok(())
}

fn char_len(s: &str) -> usize {
    if s.is_ascii() {
        s.len()
    } else {
        s.chars().count()
    }
}

fn substr(s: &str, m: f64, n: Option<f64>) -> String {
    let start = m.round();
    let end = n.map_or(f64::INFINITY, |n| start + n.round());
    if start.is_nan() || end.is_nan() {
        return String::new();
    }
    let from = start.max(1.0);
    let to = end.min(char_len(s) as f64 + 1.0);
    if to <= from {
        return String::new();
    }
    s.chars()
        .skip(from as usize - 1)
        .take((to - from) as usize)
        .collect()
}

/// Expand a `sub`/`gsub`/`gensub` replacement for one match. `&` is the match; `\&` and
/// `\\` are literals; with `groups`, `\0`..`\9` name capture groups.
fn expand(repl: &str, caps: &Captures<'_>, groups: bool, out: &mut String) {
    let mut chars = repl.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '&' => out.push_str(&caps[0]),
            '\\' => match chars.peek().copied() {
                Some('&') => {
                    out.push('&');
                    chars.next();
                }
                Some('\\') => {
                    out.push('\\');
                    chars.next();
                }
                Some(d) if groups && d.is_ascii_digit() => {
                    chars.next();
                    let n = d.to_digit(10).unwrap_or(0) as usize;
                    out.push_str(caps.get(n).map_or("", |m| m.as_str()));
                }
                _ => out.push('\\'),
            },
            c => out.push(c),
        }
    }
}

/// Replace matches of `re` in `text`; returns the new text and the number of replacements.
/// An empty match right after a non-empty one is skipped, as awk does.
fn replace_matches(
    re: &Regex,
    text: &str,
    which: &Which,
    repl: &str,
    groups: bool,
) -> RResult<(String, usize)> {
    let mut out = String::new();
    let mut last = 0;
    let mut count = 0;
    let mut seen = 0;
    let mut nonempty_end = None;
    for caps in re.captures_iter(text) {
        let Some(m) = caps.get(0) else { continue };
        if m.is_empty() && nonempty_end == Some(m.start()) {
            continue;
        }
        if !m.is_empty() {
            nonempty_end = Some(m.end());
        }
        seen += 1;
        let selected = match which {
            Which::First => seen == 1,
            Which::All => true,
            Which::Nth(n) => seen == *n,
        };
        if selected {
            out.push_str(&text[last..m.start()]);
            expand(repl, &caps, groups, &mut out);
            last = m.end();
            count += 1;
            if out.len() > MAX_STRING {
                return Err(Stop::Error(format!(
                    "string longer than {MAX_STRING} bytes"
                )));
            }
            if !matches!(which, Which::All) {
                break;
            }
        }
    }
    out.push_str(&text[last..]);
    Ok((out, count))
}

impl Interp<'_> {
    fn eval_str(&mut self, expr: &Expr) -> RResult<Rc<str>> {
        let v = self.eval(expr)?;
        Ok(self.to_s(&v))
    }

    fn eval_num(&mut self, expr: &Expr) -> RResult<f64> {
        Ok(self.eval(expr)?.to_num())
    }

    fn array_arg(&mut self, name: &str, expr: &Expr) -> RResult<super::value::ArrRef> {
        match expr {
            Expr::Var(v) => self.array(*v),
            _ => Err(Stop::Error(format!("{name}: argument is not an array"))),
        }
    }

    pub fn call_builtin(&mut self, b: Builtin, args: &[Expr]) -> RResult<Value> {
        match b {
            Builtin::Length => {
                expect_args("length", args, 0, 1)?;
                match args.first() {
                    None => {
                        let text = self.rec.text(&self.cfg);
                        Ok(Value::Num(char_len(&text) as f64))
                    }
                    Some(Expr::Var(v)) if self.is_array(*v) => {
                        let array = self.array(*v)?;
                        let len = array.borrow().len();
                        Ok(Value::Num(len as f64))
                    }
                    Some(e) => Ok(Value::Num(char_len(&self.eval_str(e)?) as f64)),
                }
            }
            Builtin::Substr => {
                expect_args("substr", args, 2, 3)?;
                let s = self.eval_str(&args[0])?;
                let m = self.eval_num(&args[1])?;
                let n = match args.get(2) {
                    Some(e) => Some(self.eval_num(e)?),
                    None => None,
                };
                Ok(Value::Str(Rc::from(substr(&s, m, n))))
            }
            Builtin::Index => {
                expect_args("index", args, 2, 2)?;
                let s = self.eval_str(&args[0])?;
                let t = self.eval_str(&args[1])?;
                let pos = match s.find(&*t) {
                    Some(i) if !t.is_empty() => char_len(&s[..i]) + 1,
                    _ => 0,
                };
                Ok(Value::Num(pos as f64))
            }
            Builtin::Split => self.split(args),
            Builtin::Sub | Builtin::Gsub => {
                expect_args("sub/gsub", args, 2, 3)?;
                let re = self.regex_of(&args[0])?;
                let repl = self.eval_str(&args[1])?;
                let default_target = Expr::Field(Box::new(Expr::Num(0.0)));
                let target = args.get(2).unwrap_or(&default_target);
                let text = self.eval_str(target)?;
                let which = if b == Builtin::Gsub {
                    Which::All
                } else {
                    Which::First
                };
                let (result, count) = replace_matches(&re, &text, &which, &repl, false)?;
                if count > 0 && matches!(target, Expr::Var(_) | Expr::Field(_) | Expr::Index(..)) {
                    self.assign_to(target, Value::Str(Rc::from(result)))?;
                }
                Ok(Value::Num(count as f64))
            }
            Builtin::Gensub => {
                expect_args("gensub", args, 3, 4)?;
                let re = self.regex_of(&args[0])?;
                let repl = self.eval_str(&args[1])?;
                let how = self.eval_str(&args[2])?;
                let text = match args.get(3) {
                    Some(e) => self.eval_str(e)?,
                    None => self.rec.text(&self.cfg),
                };
                let which = if how.starts_with(['g', 'G']) {
                    Which::All
                } else {
                    Which::Nth(super::value::str_to_num(&how).max(1.0) as usize)
                };
                let (result, _) = replace_matches(&re, &text, &which, &repl, true)?;
                Ok(Value::Str(Rc::from(result)))
            }
            Builtin::Match => self.match_builtin(args),
            Builtin::Sprintf => {
                expect_args("sprintf", args, 1, usize::MAX)?;
                let text = self.format_args(args)?;
                Ok(Value::Str(Rc::from(text)))
            }
            Builtin::Sin => self.math(args, f64::sin),
            Builtin::Cos => self.math(args, f64::cos),
            Builtin::Exp => self.math(args, f64::exp),
            Builtin::Log => self.math(args, f64::ln),
            Builtin::Sqrt => self.math(args, f64::sqrt),
            Builtin::Int => self.math(args, f64::trunc),
            Builtin::Atan2 => {
                expect_args("atan2", args, 2, 2)?;
                let y = self.eval_num(&args[0])?;
                let x = self.eval_num(&args[1])?;
                Ok(Value::Num(y.atan2(x)))
            }
            Builtin::Rand => {
                expect_args("rand", args, 0, 0)?;
                Ok(Value::Num(self.next_rand()))
            }
            Builtin::Srand => {
                expect_args("srand", args, 0, 1)?;
                let seed = match args.first() {
                    Some(e) => self.eval_num(e)?,
                    None => now_secs(),
                };
                let previous = std::mem::replace(&mut self.seed, seed);
                self.rng_state = seed as i64 as u64;
                Ok(Value::Num(previous))
            }
            Builtin::Tolower => {
                expect_args("tolower", args, 1, 1)?;
                Ok(Value::Str(Rc::from(
                    self.eval_str(&args[0])?.to_lowercase(),
                )))
            }
            Builtin::Toupper => {
                expect_args("toupper", args, 1, 1)?;
                Ok(Value::Str(Rc::from(
                    self.eval_str(&args[0])?.to_uppercase(),
                )))
            }
            Builtin::System => {
                expect_args("system", args, 1, 1)?;
                let command = self.eval_str(&args[0])?;
                Ok(Value::Num(self.io.system(&command)?))
            }
            Builtin::Close => {
                expect_args("close", args, 1, 2)?;
                let name = self.eval_str(&args[0])?;
                Ok(Value::Num(self.io.close(&name)?))
            }
            Builtin::Fflush => {
                expect_args("fflush", args, 0, 1)?;
                let name = match args.first() {
                    Some(e) => self.eval_str(e)?,
                    None => Rc::from(""),
                };
                if name.is_empty() {
                    self.io.flush_streams()?;
                    return Ok(Value::Num(0.0));
                }
                let open = self.io.flush_named(&name)?;
                Ok(Value::Num(if open { 0.0 } else { -1.0 }))
            }
            Builtin::Systime => {
                expect_args("systime", args, 0, 0)?;
                Ok(Value::Num(now_secs()))
            }
        }
    }

    fn is_array(&self, var: Var) -> bool {
        match var {
            Var::Global(slot) => {
                matches!(self.globals.get(slot), Some(super::interp::Cell::Arr(_)))
            }
            Var::Local(i) => {
                matches!(
                    self.frames.last().and_then(|f| f.get(i)),
                    Some(super::interp::Cell::Arr(_))
                )
            }
        }
    }

    fn math(&mut self, args: &[Expr], f: fn(f64) -> f64) -> RResult<Value> {
        expect_args("math function", args, 1, 1)?;
        Ok(Value::Num(f(self.eval_num(&args[0])?)))
    }

    fn next_rand(&mut self) -> f64 {
        // splitmix64
        self.rng_state = self.rng_state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut x = self.rng_state;
        x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        x ^= x >> 31;
        (x >> 11) as f64 / (1u64 << 53) as f64
    }

    fn split(&mut self, args: &[Expr]) -> RResult<Value> {
        expect_args("split", args, 2, 3)?;
        let text = self.eval_str(&args[0])?;
        let array = self.array_arg("split", &args[1])?;
        let parts = match args.get(2) {
            Some(Expr::Regex(re)) => split_regex(&text, re),
            Some(e) => {
                let fs = self.eval_str(e)?;
                split_fields(&text, &fs, false, &mut self.rx)?
            }
            None => {
                let fs = self.cfg.fs.clone();
                split_fields(&text, &fs, false, &mut self.rx)?
            }
        };
        let mut array = array.borrow_mut();
        array.clear();
        for (i, part) in parts.iter().enumerate() {
            match array.entry(&(i + 1).to_string()) {
                Some(slot) => *slot = Value::from_input(part.clone()),
                None => return Err(Stop::Error("array too large".into())),
            }
        }
        Ok(Value::Num(parts.len() as f64))
    }

    fn match_builtin(&mut self, args: &[Expr]) -> RResult<Value> {
        expect_args("match", args, 2, 3)?;
        let text = self.eval_str(&args[0])?;
        let re = self.regex_of(&args[1])?;
        let (start, length) = match re.captures(&text) {
            Some(caps) => {
                let Some(m) = caps.get(0) else {
                    return Ok(Value::Num(0.0));
                };
                if let Some(arr) = args.get(2) {
                    let array = self.array_arg("match", arr)?;
                    let mut array = array.borrow_mut();
                    array.clear();
                    for (i, group) in caps.iter().enumerate() {
                        if let (Some(g), Some(slot)) = (group, array.entry(&i.to_string())) {
                            *slot = Value::from_input(Rc::from(g.as_str()));
                        }
                    }
                }
                (
                    char_len(&text[..m.start()]) + 1,
                    char_len(m.as_str()) as f64,
                )
            }
            None => {
                if let Some(arr) = args.get(2) {
                    self.array_arg("match", arr)?.borrow_mut().clear();
                }
                (0, -1.0)
            }
        };
        self.globals[RSTART] = super::interp::Cell::Val(Value::Num(start as f64));
        self.globals[RLENGTH] = super::interp::Cell::Val(Value::Num(length));
        Ok(Value::Num(start as f64))
    }
}

fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs() as f64)
}
