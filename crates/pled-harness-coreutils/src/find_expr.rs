//! The expression language of `find`: tests, actions, `!`, `-a`, `-o` and `( )`.
//!
//! Precedence, tightest first: `!`, `-a` (also implied by juxtaposition), `-o`. Global
//! options (`-maxdepth`, `-mindepth`, `-depth`, `-H`, `-L`, `-P`) are accepted anywhere and
//! evaluate to true, like GNU find. When the expression holds no action other than
//! `-prune`, `-print` is added around it.

use std::path::Path;
use std::time::SystemTime;

use crate::UtilError;
use crate::args::parse_usize;
use crate::io::resolve;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum FileKind {
    File,
    Dir,
    Link,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Cmp {
    Greater,
    Less,
    Equal,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Stamp {
    Modified,
    Accessed,
}

pub(crate) enum Test {
    Name(String, bool),
    Path(String),
    Kind(FileKind),
    /// Value, the sign prefix (`+`/`-`) if given, and whether the value is in bytes (`c`).
    Size(u64, Option<char>, bool),
    Newer(SystemTime),
    Empty,
    /// `-mtime`, `-mmin`, `-atime`, `-amin`: whole units of `unit_secs` since the stamp.
    Age {
        stamp: Stamp,
        unit_secs: i64,
        cmp: Cmp,
        n: i64,
    },
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Action {
    Print,
    Print0,
    Delete,
    Prune,
}

pub(crate) enum Expr {
    True,
    Test(Test),
    Action(Action),
    Not(Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
}

#[derive(Default)]
pub(crate) struct Global {
    pub follow: bool,
    pub max_depth: Option<usize>,
    pub min_depth: usize,
    /// Visit a directory after its contents (`-depth`, implied by `-delete`).
    pub depth_first: bool,
}

struct Parser<'a> {
    tokens: &'a [String],
    pos: usize,
    cwd: &'a Path,
    global: Global,
    /// An action that prints or deletes was seen (`-prune` does not count).
    has_action: bool,
    depth: usize,
}

const MAX_NESTING: usize = 64;

/// Parse the words after the START paths.
pub(crate) fn parse(tokens: &[String], cwd: &Path) -> Result<(Expr, Global), UtilError> {
    let mut p = Parser {
        tokens,
        pos: 0,
        cwd,
        global: Global::default(),
        has_action: false,
        depth: 0,
    };
    let expr = if tokens.is_empty() {
        Expr::True
    } else {
        let e = p.or()?;
        if let Some(extra) = p.tokens.get(p.pos) {
            return Err(UtilError::usage(if extra == ")" {
                "unmatched ) in the expression".to_string()
            } else {
                format!("unexpected '{extra}' (paths must precede the expression)")
            }));
        }
        e
    };
    let expr = if p.has_action {
        expr
    } else {
        Expr::And(Box::new(expr), Box::new(Expr::Action(Action::Print)))
    };
    Ok((expr, p.global))
}

impl Parser<'_> {
    fn peek(&self) -> Option<&str> {
        self.tokens.get(self.pos).map(String::as_str)
    }

    fn or(&mut self) -> Result<Expr, UtilError> {
        let mut left = self.and()?;
        while matches!(self.peek(), Some("-o" | "-or")) {
            self.pos += 1;
            let right = self.and()?;
            left = Expr::Or(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn and(&mut self) -> Result<Expr, UtilError> {
        let mut left = self.not()?;
        loop {
            match self.peek() {
                None | Some("-o" | "-or" | ")") => return Ok(left),
                Some("-a" | "-and") => self.pos += 1,
                Some(_) => {}
            }
            let right = self.not()?;
            left = Expr::And(Box::new(left), Box::new(right));
        }
    }

    fn not(&mut self) -> Result<Expr, UtilError> {
        if matches!(self.peek(), Some("!" | "-not")) {
            self.pos += 1;
            return Ok(Expr::Not(Box::new(self.not()?)));
        }
        self.primary()
    }

    fn value(&mut self, name: &str) -> Result<String, UtilError> {
        let v = self
            .tokens
            .get(self.pos)
            .ok_or_else(|| UtilError::usage(format!("missing argument to `{name}`")))?;
        self.pos += 1;
        Ok(v.clone())
    }

    fn primary(&mut self) -> Result<Expr, UtilError> {
        let tokens = self.tokens;
        let Some(token) = tokens.get(self.pos) else {
            return Err(UtilError::usage(
                "expected an expression after the operator",
            ));
        };
        self.pos += 1;
        let token = token.as_str();
        let test = |t: Test| Ok(Expr::Test(t));
        match token {
            "(" => {
                if self.depth >= MAX_NESTING {
                    return Err(UtilError::usage("expression nested too deeply"));
                }
                self.depth += 1;
                let inner = self.or()?;
                self.depth -= 1;
                if self.peek() != Some(")") {
                    return Err(UtilError::usage("missing closing ) in the expression"));
                }
                self.pos += 1;
                Ok(inner)
            }
            ")" => Err(UtilError::usage("unexpected ) in the expression")),
            "-maxdepth" => {
                self.global.max_depth = Some(parse_usize("maxdepth", &self.value(token)?)?);
                Ok(Expr::True)
            }
            "-mindepth" => {
                self.global.min_depth = parse_usize("mindepth", &self.value(token)?)?;
                Ok(Expr::True)
            }
            "-depth" => {
                self.global.depth_first = true;
                Ok(Expr::True)
            }
            "-H" | "-P" => {
                self.global.follow = false;
                Ok(Expr::True)
            }
            "-L" => {
                self.global.follow = true;
                Ok(Expr::True)
            }
            "-type" => {
                let v = self.value(token)?;
                let kind = match v.as_str() {
                    "f" => FileKind::File,
                    "d" => FileKind::Dir,
                    "l" => FileKind::Link,
                    other => {
                        return Err(UtilError::usage(format!(
                            "unsupported -type '{other}' (use f, d or l)"
                        )));
                    }
                };
                test(Test::Kind(kind))
            }
            "-name" => test(Test::Name(self.value(token)?, false)),
            "-iname" => test(Test::Name(self.value(token)?, true)),
            "-path" => test(Test::Path(self.value(token)?)),
            "-size" => self.size(token),
            "-newer" => {
                let v = self.value(token)?;
                let meta = std::fs::metadata(resolve(self.cwd, &v))
                    .map_err(|e| crate::io::io_error(&v, &e))?;
                test(Test::Newer(
                    meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                ))
            }
            "-empty" => test(Test::Empty),
            "-mtime" => self.age(token, Stamp::Modified, 86_400),
            "-mmin" => self.age(token, Stamp::Modified, 60),
            "-atime" => self.age(token, Stamp::Accessed, 86_400),
            "-amin" => self.age(token, Stamp::Accessed, 60),
            "-print" => self.action(Action::Print),
            "-print0" => self.action(Action::Print0),
            "-delete" => {
                self.global.depth_first = true;
                self.action(Action::Delete)
            }
            "-prune" => Ok(Expr::Action(Action::Prune)),
            other if other.starts_with('-') => Err(UtilError::usage(format!(
                "unsupported test '{other}' (supported: -maxdepth -mindepth -depth -type -name -iname -path -size -newer -empty -mtime -mmin -atime -amin -print -print0 -delete -prune, with ! -a -o and parentheses)"
            ))),
            other => Err(UtilError::usage(format!(
                "unexpected '{other}' (paths must precede the expression)"
            ))),
        }
    }

    fn action(&mut self, action: Action) -> Result<Expr, UtilError> {
        self.has_action = true;
        Ok(Expr::Action(action))
    }

    fn size(&mut self, token: &str) -> Result<Expr, UtilError> {
        let v = self.value(token)?;
        let (sign, rest) = match v.chars().next() {
            Some(c @ ('+' | '-')) => (Some(c), &v[1..]),
            _ => (None, v.as_str()),
        };
        let (digits, bytes) = match rest.strip_suffix('c') {
            Some(d) => (d, true),
            None => (rest, false),
        };
        let n: u64 = digits
            .parse()
            .map_err(|_| UtilError::usage(format!("invalid -size value '{v}'")))?;
        Ok(Expr::Test(Test::Size(n, sign, bytes)))
    }

    fn age(&mut self, token: &str, stamp: Stamp, unit_secs: i64) -> Result<Expr, UtilError> {
        let v = self.value(token)?;
        let (cmp, digits) = match v.chars().next() {
            Some('+') => (Cmp::Greater, &v[1..]),
            Some('-') => (Cmp::Less, &v[1..]),
            _ => (Cmp::Equal, v.as_str()),
        };
        let n: i64 = digits
            .parse()
            .map_err(|_| UtilError::usage(format!("invalid argument '{v}' to {token}")))?;
        Ok(Expr::Test(Test::Age {
            stamp,
            unit_secs,
            cmp,
            n,
        }))
    }
}
