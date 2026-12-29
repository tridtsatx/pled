//! Built-in Excel functions, value coercions, operators, and criteria matching.

use std::cmp::Ordering;

use super::eval::ArgVal;
use super::{BinOp, FormulaError, FormulaValue};

pub(crate) fn finite_or_num_err(n: f64) -> FormulaValue {
    if n.is_finite() {
        FormulaValue::Number(if n == 0.0 { 0.0 } else { n })
    } else {
        FormulaValue::Error(FormulaError::Num)
    }
}

pub(crate) fn to_number(v: &FormulaValue) -> Result<f64, FormulaError> {
    match v {
        FormulaValue::Empty => Ok(0.0),
        FormulaValue::Number(n) => Ok(*n),
        FormulaValue::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        FormulaValue::Text(s) => s
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .ok_or(FormulaError::Value),
        FormulaValue::Error(e) => Err(*e),
    }
}

pub(crate) fn to_bool(v: &FormulaValue) -> Result<bool, FormulaError> {
    match v {
        FormulaValue::Empty => Ok(false),
        FormulaValue::Bool(b) => Ok(*b),
        FormulaValue::Number(n) => Ok(*n != 0.0),
        FormulaValue::Text(s) if s.eq_ignore_ascii_case("TRUE") => Ok(true),
        FormulaValue::Text(s) if s.eq_ignore_ascii_case("FALSE") => Ok(false),
        FormulaValue::Text(_) => Err(FormulaError::Value),
        FormulaValue::Error(e) => Err(*e),
    }
}

pub(crate) fn eval_binary(op: BinOp, lhs: FormulaValue, rhs: FormulaValue) -> FormulaValue {
    if let FormulaValue::Error(e) = lhs {
        return FormulaValue::Error(e);
    }
    if let FormulaValue::Error(e) = rhs {
        return FormulaValue::Error(e);
    }
    match op {
        BinOp::Concat => {
            let mut s = lhs.to_display_string();
            s.push_str(&rhs.to_display_string());
            FormulaValue::Text(s)
        }
        BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
            let ord = compare_values(&lhs, &rhs);
            let res = match op {
                BinOp::Eq => ord == Ordering::Equal,
                BinOp::Ne => ord != Ordering::Equal,
                BinOp::Lt => ord == Ordering::Less,
                BinOp::Le => ord != Ordering::Greater,
                BinOp::Gt => ord == Ordering::Greater,
                BinOp::Ge => ord != Ordering::Less,
                _ => false,
            };
            FormulaValue::Bool(res)
        }
        BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Pow => {
            let (Ok(a), Ok(b)) = (to_number(&lhs), to_number(&rhs)) else {
                return FormulaValue::Error(FormulaError::Value);
            };
            match op {
                BinOp::Add => finite_or_num_err(a + b),
                BinOp::Sub => finite_or_num_err(a - b),
                BinOp::Mul => finite_or_num_err(a * b),
                BinOp::Div if b == 0.0 => FormulaValue::Error(FormulaError::Div0),
                BinOp::Div => finite_or_num_err(a / b),
                BinOp::Pow => finite_or_num_err(a.powf(b)),
                _ => FormulaValue::Error(FormulaError::Value),
            }
        }
    }
}

pub(crate) fn eval_eager_fn(name: &str, args: &[ArgVal]) -> FormulaValue {
    match name {
        "SUM" => fn_sum(args),
        "AVERAGE" => fn_average(args),
        "MIN" => fn_min_max(args, false),
        "MAX" => fn_min_max(args, true),
        "COUNT" => fn_count(args),
        "COUNTA" => fn_counta(args),
        "AND" => fn_and_or(args, true),
        "OR" => fn_and_or(args, false),
        "NOT" => fn_not(args),
        "ROUND" => fn_round(args, RoundMode::Nearest),
        "ROUNDUP" => fn_round(args, RoundMode::Up),
        "ROUNDDOWN" => fn_round(args, RoundMode::Down),
        "ABS" => fn_unary_num(args, f64::abs),
        "SQRT" => fn_sqrt(args),
        "CONCAT" | "CONCATENATE" => fn_concat(args),
        _ => FormulaValue::Error(FormulaError::Name),
    }
}

fn compare_values(a: &FormulaValue, b: &FormulaValue) -> Ordering {
    match (a, b) {
        (FormulaValue::Empty, FormulaValue::Empty) => Ordering::Equal,
        (FormulaValue::Empty, FormulaValue::Number(n)) => 0.0f64.total_cmp(n),
        (FormulaValue::Number(n), FormulaValue::Empty) => n.total_cmp(&0.0),
        (FormulaValue::Empty, FormulaValue::Text(s)) => "".cmp(s.as_str()),
        (FormulaValue::Text(s), FormulaValue::Empty) => s.as_str().cmp(""),
        (FormulaValue::Empty, FormulaValue::Bool(v)) => false.cmp(v),
        (FormulaValue::Bool(v), FormulaValue::Empty) => v.cmp(&false),
        (FormulaValue::Number(x), FormulaValue::Number(y)) => x.total_cmp(y),
        (FormulaValue::Text(x), FormulaValue::Text(y)) => x.to_lowercase().cmp(&y.to_lowercase()),
        (FormulaValue::Bool(x), FormulaValue::Bool(y)) => x.cmp(y),
        (FormulaValue::Number(_), FormulaValue::Text(_) | FormulaValue::Bool(_)) => Ordering::Less,
        (FormulaValue::Text(_), FormulaValue::Number(_)) => Ordering::Greater,
        (FormulaValue::Text(_), FormulaValue::Bool(_)) => Ordering::Less,
        (FormulaValue::Bool(_), FormulaValue::Number(_) | FormulaValue::Text(_)) => {
            Ordering::Greater
        }
        (FormulaValue::Error(_), _) | (_, FormulaValue::Error(_)) => Ordering::Equal,
    }
}

fn collect_numbers(args: &[ArgVal]) -> Result<Vec<f64>, FormulaError> {
    let mut nums = Vec::new();
    for arg in args {
        match arg {
            ArgVal::Range(vals) => {
                for v in vals {
                    match v {
                        FormulaValue::Number(n) => nums.push(*n),
                        FormulaValue::Error(e) => return Err(*e),
                        _ => {}
                    }
                }
            }
            ArgVal::Single(FormulaValue::Empty) => {}
            ArgVal::Single(v) => nums.push(to_number(v)?),
        }
    }
    Ok(nums)
}

fn fn_sum(args: &[ArgVal]) -> FormulaValue {
    match collect_numbers(args) {
        Ok(nums) => finite_or_num_err(nums.into_iter().sum()),
        Err(e) => FormulaValue::Error(e),
    }
}

fn fn_average(args: &[ArgVal]) -> FormulaValue {
    match collect_numbers(args) {
        Ok(nums) if nums.is_empty() => FormulaValue::Error(FormulaError::Div0),
        Ok(nums) => {
            let count = nums.len() as f64;
            finite_or_num_err(nums.into_iter().sum::<f64>() / count)
        }
        Err(e) => FormulaValue::Error(e),
    }
}

fn fn_min_max(args: &[ArgVal], is_max: bool) -> FormulaValue {
    match collect_numbers(args) {
        Ok(nums) if nums.is_empty() => FormulaValue::Number(0.0),
        Ok(nums) => {
            let acc = nums.into_iter().fold(
                if is_max {
                    f64::NEG_INFINITY
                } else {
                    f64::INFINITY
                },
                if is_max { f64::max } else { f64::min },
            );
            finite_or_num_err(acc)
        }
        Err(e) => FormulaValue::Error(e),
    }
}

fn fn_count(args: &[ArgVal]) -> FormulaValue {
    let mut count = 0usize;
    for arg in args {
        match arg {
            ArgVal::Range(vals) => {
                count += vals
                    .iter()
                    .filter(|v| matches!(v, FormulaValue::Number(_)))
                    .count();
            }
            ArgVal::Single(FormulaValue::Number(_) | FormulaValue::Bool(_)) => {
                count += 1;
            }
            ArgVal::Single(v) if to_number(v).is_ok() && !matches!(v, FormulaValue::Empty) => {
                count += 1;
            }
            ArgVal::Single(_) => {}
        }
    }
    FormulaValue::Number(count as f64)
}

fn fn_counta(args: &[ArgVal]) -> FormulaValue {
    let mut count = 0usize;
    for arg in args {
        match arg {
            ArgVal::Range(vals) => {
                count += vals
                    .iter()
                    .filter(|v| !matches!(v, FormulaValue::Empty))
                    .count();
            }
            ArgVal::Single(v) if !matches!(v, FormulaValue::Empty) => count += 1,
            ArgVal::Single(_) => {}
        }
    }
    FormulaValue::Number(count as f64)
}

fn fn_and_or(args: &[ArgVal], is_and: bool) -> FormulaValue {
    let mut seen = false;
    let mut acc = is_and;
    for arg in args {
        match arg {
            ArgVal::Range(vals) => {
                for v in vals {
                    match v {
                        FormulaValue::Bool(b) => {
                            seen = true;
                            acc = if is_and { acc && *b } else { acc || *b };
                        }
                        FormulaValue::Number(n) => {
                            seen = true;
                            let b = *n != 0.0;
                            acc = if is_and { acc && b } else { acc || b };
                        }
                        FormulaValue::Error(e) => return FormulaValue::Error(*e),
                        _ => {}
                    }
                }
            }
            ArgVal::Single(v) => match to_bool(v) {
                Ok(b) => {
                    seen = true;
                    acc = if is_and { acc && b } else { acc || b };
                }
                Err(e) => return FormulaValue::Error(e),
            },
        }
    }
    if !seen {
        return FormulaValue::Error(FormulaError::Value);
    }
    FormulaValue::Bool(acc)
}

fn fn_not(args: &[ArgVal]) -> FormulaValue {
    let [ArgVal::Single(v)] = args else {
        return FormulaValue::Error(FormulaError::Value);
    };
    match to_bool(v) {
        Ok(b) => FormulaValue::Bool(!b),
        Err(e) => FormulaValue::Error(e),
    }
}

#[derive(Clone, Copy)]
enum RoundMode {
    Nearest,
    Up,
    Down,
}

fn fn_round(args: &[ArgVal], mode: RoundMode) -> FormulaValue {
    let Some(ArgVal::Single(x_val)) = args.first() else {
        return FormulaValue::Error(FormulaError::Value);
    };
    if args.len() > 2 {
        return FormulaValue::Error(FormulaError::Value);
    }
    let x = match to_number(x_val) {
        Ok(n) => n,
        Err(e) => return FormulaValue::Error(e),
    };
    let digits = match args.get(1) {
        None => 0,
        Some(ArgVal::Single(d_val)) => match to_number(d_val) {
            Ok(d) => d.trunc().clamp(-15.0, 15.0) as i32,
            Err(e) => return FormulaValue::Error(e),
        },
        Some(ArgVal::Range(_)) => return FormulaValue::Error(FormulaError::Value),
    };
    let factor = 10.0f64.powi(digits);
    let scaled = x * factor;
    let rounded = match mode {
        RoundMode::Nearest => scaled.round(),
        RoundMode::Up => {
            if scaled >= 0.0 {
                scaled.ceil()
            } else {
                scaled.floor()
            }
        }
        RoundMode::Down => scaled.trunc(),
    };
    finite_or_num_err(rounded / factor)
}

fn fn_unary_num(args: &[ArgVal], f: fn(f64) -> f64) -> FormulaValue {
    let [ArgVal::Single(v)] = args else {
        return FormulaValue::Error(FormulaError::Value);
    };
    match to_number(v) {
        Ok(n) => finite_or_num_err(f(n)),
        Err(e) => FormulaValue::Error(e),
    }
}

fn fn_sqrt(args: &[ArgVal]) -> FormulaValue {
    let [ArgVal::Single(v)] = args else {
        return FormulaValue::Error(FormulaError::Value);
    };
    match to_number(v) {
        Ok(n) if n < 0.0 => FormulaValue::Error(FormulaError::Num),
        Ok(n) => finite_or_num_err(n.sqrt()),
        Err(e) => FormulaValue::Error(e),
    }
}

fn fn_concat(args: &[ArgVal]) -> FormulaValue {
    let mut out = String::new();
    for arg in args {
        match arg {
            ArgVal::Single(FormulaValue::Error(e)) => return FormulaValue::Error(*e),
            ArgVal::Single(v) => out.push_str(&v.to_display_string()),
            ArgVal::Range(vals) => {
                for v in vals {
                    if let FormulaValue::Error(e) = v {
                        return FormulaValue::Error(*e);
                    }
                    out.push_str(&v.to_display_string());
                }
            }
        }
    }
    FormulaValue::Text(out)
}

pub(crate) fn matches_criteria(cell: &FormulaValue, crit: &FormulaValue) -> bool {
    match crit {
        FormulaValue::Empty => matches!(cell, FormulaValue::Empty),
        FormulaValue::Number(n) => {
            matches!(cell, FormulaValue::Number(c) if (*c - *n).abs() < 1e-12)
        }
        FormulaValue::Bool(b) => matches!(cell, FormulaValue::Bool(c) if c == b),
        FormulaValue::Error(_) => false,
        FormulaValue::Text(raw) => {
            let (op, rest) = if let Some(r) = raw.strip_prefix(">=") {
                (">=", r)
            } else if let Some(r) = raw.strip_prefix("<=") {
                ("<=", r)
            } else if let Some(r) = raw.strip_prefix("<>") {
                ("<>", r)
            } else if let Some(r) = raw.strip_prefix('>') {
                (">", r)
            } else if let Some(r) = raw.strip_prefix('<') {
                ("<", r)
            } else if let Some(r) = raw.strip_prefix('=') {
                ("=", r)
            } else {
                ("=", raw.as_str())
            };
            if let Ok(target) = rest.trim().parse::<f64>()
                && target.is_finite()
            {
                return match (op, cell) {
                    ("=", FormulaValue::Number(n)) => (*n - target).abs() < 1e-12,
                    ("<>", FormulaValue::Number(n)) => (*n - target).abs() >= 1e-12,
                    ("<>", _) => true,
                    (">", FormulaValue::Number(n)) => *n > target,
                    (">=", FormulaValue::Number(n)) => *n >= target,
                    ("<", FormulaValue::Number(n)) => *n < target,
                    ("<=", FormulaValue::Number(n)) => *n <= target,
                    _ => false,
                };
            }
            if op == "=" && rest.is_empty() {
                return matches!(cell, FormulaValue::Empty);
            }
            if op == "<>" && rest.is_empty() {
                return !matches!(cell, FormulaValue::Empty);
            }
            let text = cell.to_display_string().to_lowercase();
            let pat = rest.to_lowercase();
            match op {
                "=" => wildcard_match(&pat, &text),
                "<>" => !wildcard_match(&pat, &text),
                ">" => text > pat,
                ">=" => text >= pat,
                "<" => text < pat,
                "<=" => text <= pat,
                _ => false,
            }
        }
    }
}

fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_pi: Option<usize> = None;
    let mut star_ti = 0usize;

    while ti < t.len() {
        if pi < p.len() && p[pi] == '*' {
            star_pi = Some(pi);
            star_ti = ti;
            pi += 1;
        } else if pi < p.len() && p[pi] == '~' && pi + 1 < p.len() && p[pi + 1] == t[ti] {
            pi += 2;
            ti += 1;
        } else if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            star_ti += 1;
            ti = star_ti;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}
