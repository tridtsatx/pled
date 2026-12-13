//! `expr EXPRESSION`: arithmetic, comparison, logic and `STRING : REGEX` over words.
//!
//! Operators, loosest first: `|`, `&`, `= == != < <= > >=`, `+ -`, `* / %`, `:`; plus
//! `( )` and the keywords `match STRING REGEX`, `substr STRING POS LEN`, `index STRING
//! CHARS`, `length STRING` and `+ TOKEN` (TOKEN as a plain string). Integers are 64-bit.
//! Exit 0 for a non-null result, 1 for null or 0, 2 for a syntax error or bad operand,
//! 3 for an invalid regex.

use std::path::Path;

use crate::re::{Anchor, Flavor, Re, Syntax};
use crate::{UtilOutput, UtilResult};

#[cfg(test)]
#[path = "expr_tests.rs"]
mod expr_tests;

#[derive(Debug, Clone, PartialEq)]
enum Value {
    Int(i64),
    Str(String),
}

impl Value {
    fn text(&self) -> String {
        match self {
            Value::Int(i) => i.to_string(),
            Value::Str(s) => s.clone(),
        }
    }

    fn int(&self) -> Option<i64> {
        match self {
            Value::Int(i) => Some(*i),
            Value::Str(s) => s.parse().ok(),
        }
    }

    fn is_null(&self) -> bool {
        match self {
            Value::Int(i) => *i == 0,
            Value::Str(s) => s.is_empty() || s.parse::<i64>() == Ok(0),
        }
    }
}

/// A failure with the exit status `expr` gives it.
struct Fail {
    code: i32,
    message: String,
}

fn fail(code: i32, message: impl Into<String>) -> Fail {
    Fail {
        code,
        message: message.into(),
    }
}

enum Node {
    Word(String),
    Binary(&'static str, Box<Node>, Box<Node>),
    Func(&'static str, Vec<Node>),
}

struct Parser<'a> {
    words: &'a [String],
    pos: usize,
    depth: usize,
}

const MAX_DEPTH: usize = 64;
const BINARY: &[&[&str]] = &[
    &["|"],
    &["&"],
    &["=", "==", "!=", "<", "<=", ">", ">="],
    &["+", "-"],
    &["*", "/", "%"],
    &[":"],
];

impl Parser<'_> {
    fn peek(&self) -> Option<&str> {
        self.words.get(self.pos).map(String::as_str)
    }

    fn level(&mut self, level: usize) -> Result<Node, Fail> {
        if level == BINARY.len() {
            return self.primary();
        }
        let mut left = self.level(level + 1)?;
        while let Some(op) = self
            .peek()
            .and_then(|w| BINARY[level].iter().copied().find(|o| *o == w))
        {
            self.pos += 1;
            let right = self.level(level + 1)?;
            left = Node::Binary(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn primary(&mut self) -> Result<Node, Fail> {
        let Some(word) = self.peek().map(str::to_string) else {
            return Err(fail(2, "syntax error: missing argument"));
        };
        self.pos += 1;
        let arity = match word.as_str() {
            "(" => {
                if self.depth >= MAX_DEPTH {
                    return Err(fail(2, "expression nested too deeply"));
                }
                self.depth += 1;
                let inner = self.level(0)?;
                self.depth -= 1;
                if self.peek() != Some(")") {
                    return Err(fail(2, "syntax error: expecting ')'"));
                }
                self.pos += 1;
                return Ok(inner);
            }
            "+" => {
                // `+ TOKEN`: TOKEN is a string even if it looks like an operator.
                let token = self
                    .peek()
                    .map(str::to_string)
                    .ok_or_else(|| fail(2, "syntax error: missing argument after '+'"))?;
                self.pos += 1;
                return Ok(Node::Word(token));
            }
            "match" => Some(("match", 2)),
            "index" => Some(("index", 2)),
            "substr" => Some(("substr", 3)),
            "length" => Some(("length", 1)),
            _ => None,
        };
        let Some((name, count)) = arity else {
            return Ok(Node::Word(word));
        };
        let mut args = Vec::new();
        for _ in 0..count {
            args.push(self.primary()?);
        }
        Ok(Node::Func(name, args))
    }
}

fn eval(node: &Node) -> Result<Value, Fail> {
    match node {
        Node::Word(w) => Ok(Value::Str(w.clone())),
        Node::Binary(op, l, r) => binary(op, l, r),
        Node::Func(name, args) => {
            let values: Vec<Value> = args.iter().map(eval).collect::<Result<_, _>>()?;
            func(name, &values)
        }
    }
}

fn number(v: &Value) -> Result<i64, Fail> {
    v.int().ok_or_else(|| fail(2, "non-integer argument"))
}

fn binary(op: &str, l: &Node, r: &Node) -> Result<Value, Fail> {
    match op {
        "|" => {
            let left = eval(l)?;
            if !left.is_null() {
                return Ok(left);
            }
            let right = eval(r)?;
            Ok(if right.is_null() {
                Value::Int(0)
            } else {
                right
            })
        }
        "&" => {
            let left = eval(l)?;
            if left.is_null() {
                return Ok(Value::Int(0));
            }
            let right = eval(r)?;
            Ok(if right.is_null() { Value::Int(0) } else { left })
        }
        ":" => {
            let (s, re) = (eval(l)?, eval(r)?);
            colon(&s.text(), &re.text())
        }
        _ => {
            let (a, b) = (eval(l)?, eval(r)?);
            match op {
                "=" | "==" | "!=" | "<" | "<=" | ">" | ">=" => {
                    let ord = match (a.int(), b.int()) {
                        (Some(x), Some(y)) => x.cmp(&y),
                        _ => a.text().cmp(&b.text()),
                    };
                    let holds = match op {
                        "=" | "==" => ord.is_eq(),
                        "!=" => ord.is_ne(),
                        "<" => ord.is_lt(),
                        "<=" => ord.is_le(),
                        ">" => ord.is_gt(),
                        _ => ord.is_ge(),
                    };
                    Ok(Value::Int(i64::from(holds)))
                }
                _ => arithmetic(op, number(&a)?, number(&b)?),
            }
        }
    }
}

fn arithmetic(op: &str, x: i64, y: i64) -> Result<Value, Fail> {
    let overflow = || fail(2, "integer overflow");
    let result = match op {
        "+" => x.checked_add(y),
        "-" => x.checked_sub(y),
        "*" => x.checked_mul(y),
        "/" | "%" if y == 0 => return Err(fail(2, "division by zero")),
        "/" => x.checked_div(y),
        _ => x.checked_rem(y),
    };
    result.map(Value::Int).ok_or_else(overflow)
}

/// `STRING : REGEX`: the match is anchored at the start; the result is the first group's
/// text when the regex has one, else the number of characters matched.
fn colon(s: &str, pattern: &str) -> Result<Value, Fail> {
    let re = Re::new(pattern, Flavor::new(Syntax::Basic).anchored(Anchor::Start))
        .map_err(|e| fail(3, e.to_string()))?;
    let grouped = re.group_count() > 1;
    let caps = re.captures_at(s, 0).map_err(|e| fail(3, e.to_string()))?;
    Ok(match caps {
        None if grouped => Value::Str(String::new()),
        None => Value::Int(0),
        Some(caps) if grouped => Value::Str(
            caps.get(1)
                .copied()
                .flatten()
                .map(|(a, b)| s[a..b].to_string())
                .unwrap_or_default(),
        ),
        Some(caps) => {
            let (a, b) = caps[0].unwrap_or((0, 0));
            Value::Int(s[a..b].chars().count() as i64)
        }
    })
}

fn func(name: &str, args: &[Value]) -> Result<Value, Fail> {
    match name {
        "match" => colon(&args[0].text(), &args[1].text()),
        "length" => Ok(Value::Int(args[0].text().chars().count() as i64)),
        "index" => {
            let (s, set) = (args[0].text(), args[1].text());
            let at = s.chars().position(|c| set.contains(c));
            Ok(Value::Int(at.map_or(0, |i| i as i64 + 1)))
        }
        _ => {
            let (s, pos, len) = (args[0].text(), number(&args[1])?, number(&args[2])?);
            if pos < 1 || len < 1 {
                return Ok(Value::Str(String::new()));
            }
            let taken: String = s
                .chars()
                .skip(pos as usize - 1)
                .take(len as usize)
                .collect();
            Ok(Value::Str(taken))
        }
    }
}

pub fn expr(args: &[String], _stdin: Option<&[u8]>, _cwd: &Path) -> UtilResult {
    if args.is_empty() {
        return Ok(UtilOutput::error(2, "expr: missing operand"));
    }
    let mut parser = Parser {
        words: args,
        pos: 0,
        depth: 0,
    };
    let result = parser.level(0).and_then(|node| match parser.peek() {
        Some(extra) => Err(fail(
            2,
            format!("syntax error: unexpected argument '{extra}'"),
        )),
        None => eval(&node),
    });
    Ok(match result {
        Ok(value) => {
            UtilOutput::with_code(format!("{}\n", value.text()), i32::from(value.is_null()))
        }
        Err(f) => UtilOutput::error(f.code, format!("expr: {}", f.message)),
    })
}
