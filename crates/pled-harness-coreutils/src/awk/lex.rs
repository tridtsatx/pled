//! Awk lexer. The whole program is tokenized up front; `/` is a division or the start of a
//! regular expression depending on the previous token.

use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Builtin {
    Length,
    Substr,
    Index,
    Split,
    Sub,
    Gsub,
    Match,
    Sprintf,
    Sin,
    Cos,
    Atan2,
    Exp,
    Log,
    Sqrt,
    Int,
    Rand,
    Srand,
    Tolower,
    Toupper,
    System,
    Close,
    Fflush,
    Gensub,
    Systime,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Tok {
    Num(f64),
    Str(Rc<str>),
    Ere(String),
    Name(String),
    /// A name directly followed by `(`: a user function call.
    FuncName(String),
    Builtin(Builtin),
    Begin,
    End,
    Function,
    If,
    Else,
    While,
    For,
    Do,
    Break,
    Continue,
    Next,
    NextFile,
    Exit,
    Return,
    Delete,
    In,
    Getline,
    Print,
    Printf,
    LBrace,
    RBrace,
    LParen,
    RParen,
    LBracket,
    RBracket,
    Semi,
    Newline,
    Comma,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Caret,
    Not,
    Gt,
    Lt,
    Pipe,
    Question,
    Colon,
    Tilde,
    NoMatch,
    Dollar,
    Assign,
    AddAssign,
    SubAssign,
    MulAssign,
    DivAssign,
    ModAssign,
    PowAssign,
    Eq,
    Le,
    Ge,
    Ne,
    Incr,
    Decr,
    And,
    Or,
    Append,
    Eof,
}

#[derive(Clone, Debug)]
pub(super) struct Token {
    pub tok: Tok,
    pub line: u32,
}

fn keyword(name: &str) -> Option<Tok> {
    Some(match name {
        "BEGIN" => Tok::Begin,
        "END" => Tok::End,
        "function" | "func" => Tok::Function,
        "if" => Tok::If,
        "else" => Tok::Else,
        "while" => Tok::While,
        "for" => Tok::For,
        "do" => Tok::Do,
        "break" => Tok::Break,
        "continue" => Tok::Continue,
        "next" => Tok::Next,
        "nextfile" => Tok::NextFile,
        "exit" => Tok::Exit,
        "return" => Tok::Return,
        "delete" => Tok::Delete,
        "in" => Tok::In,
        "getline" => Tok::Getline,
        "print" => Tok::Print,
        "printf" => Tok::Printf,
        "length" => Tok::Builtin(Builtin::Length),
        "substr" => Tok::Builtin(Builtin::Substr),
        "index" => Tok::Builtin(Builtin::Index),
        "split" => Tok::Builtin(Builtin::Split),
        "sub" => Tok::Builtin(Builtin::Sub),
        "gsub" => Tok::Builtin(Builtin::Gsub),
        "match" => Tok::Builtin(Builtin::Match),
        "sprintf" => Tok::Builtin(Builtin::Sprintf),
        "sin" => Tok::Builtin(Builtin::Sin),
        "cos" => Tok::Builtin(Builtin::Cos),
        "atan2" => Tok::Builtin(Builtin::Atan2),
        "exp" => Tok::Builtin(Builtin::Exp),
        "log" => Tok::Builtin(Builtin::Log),
        "sqrt" => Tok::Builtin(Builtin::Sqrt),
        "int" => Tok::Builtin(Builtin::Int),
        "rand" => Tok::Builtin(Builtin::Rand),
        "srand" => Tok::Builtin(Builtin::Srand),
        "tolower" => Tok::Builtin(Builtin::Tolower),
        "toupper" => Tok::Builtin(Builtin::Toupper),
        "system" => Tok::Builtin(Builtin::System),
        "close" => Tok::Builtin(Builtin::Close),
        "fflush" => Tok::Builtin(Builtin::Fflush),
        "gensub" => Tok::Builtin(Builtin::Gensub),
        "systime" => Tok::Builtin(Builtin::Systime),
        _ => return None,
    })
}

/// A `/` after one of these is a division operator.
fn ends_operand(tok: &Tok) -> bool {
    matches!(
        tok,
        Tok::Num(_)
            | Tok::Str(_)
            | Tok::Ere(_)
            | Tok::Name(_)
            | Tok::Builtin(_)
            | Tok::RParen
            | Tok::RBracket
            | Tok::Dollar
            | Tok::Incr
            | Tok::Decr
    )
}

pub(super) fn lex(source: &str) -> Result<Vec<Token>, String> {
    Lexer {
        chars: source.chars().collect(),
        pos: 0,
        line: 1,
        tokens: Vec::new(),
    }
    .run()
}

struct Lexer {
    chars: Vec<char>,
    pos: usize,
    line: u32,
    tokens: Vec<Token>,
}

impl Lexer {
    fn peek(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.pos + ahead).copied()
    }

    fn err<T>(&self, msg: &str) -> Result<T, String> {
        Err(format!("syntax error at source line {}: {msg}", self.line))
    }

    fn push(&mut self, tok: Tok) {
        self.tokens.push(Token {
            tok,
            line: self.line,
        });
    }

    fn run(mut self) -> Result<Vec<Token>, String> {
        while let Some(c) = self.peek(0) {
            match c {
                ' ' | '\t' | '\r' => self.pos += 1,
                '\n' => {
                    self.push(Tok::Newline);
                    self.line += 1;
                    self.pos += 1;
                }
                '\\' if self.peek(1) == Some('\n') => {
                    self.line += 1;
                    self.pos += 2;
                }
                '\\' if self.peek(1) == Some('\r') && self.peek(2) == Some('\n') => {
                    self.line += 1;
                    self.pos += 3;
                }
                '#' => {
                    while self.peek(0).is_some_and(|c| c != '\n') {
                        self.pos += 1;
                    }
                }
                '"' => self.string()?,
                '0'..='9' => self.number(),
                '.' if self.peek(1).is_some_and(|c| c.is_ascii_digit()) => self.number(),
                c if c.is_ascii_alphabetic() || c == '_' => self.word(),
                '/' => {
                    let division = self.tokens.last().is_some_and(|t| ends_operand(&t.tok));
                    if division {
                        self.operator()?;
                    } else {
                        self.regex()?;
                    }
                }
                _ => self.operator()?,
            }
        }
        self.push(Tok::Eof);
        Ok(self.tokens)
    }

    fn number(&mut self) {
        let start = self.pos;
        while self.peek(0).is_some_and(|c| c.is_ascii_digit()) {
            self.pos += 1;
        }
        if self.peek(0) == Some('.') {
            self.pos += 1;
            while self.peek(0).is_some_and(|c| c.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(0), Some('e' | 'E')) {
            let sign = usize::from(matches!(self.peek(1), Some('+' | '-')));
            if self.peek(1 + sign).is_some_and(|c| c.is_ascii_digit()) {
                self.pos += 1 + sign;
                while self.peek(0).is_some_and(|c| c.is_ascii_digit()) {
                    self.pos += 1;
                }
            }
        }
        let text: String = self.chars[start..self.pos].iter().collect();
        self.push(Tok::Num(text.parse().unwrap_or(0.0)));
    }

    fn word(&mut self) {
        let start = self.pos;
        while self
            .peek(0)
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            self.pos += 1;
        }
        let name: String = self.chars[start..self.pos].iter().collect();
        let tok = match keyword(&name) {
            Some(tok) => tok,
            None if self.peek(0) == Some('(') => Tok::FuncName(name),
            None => Tok::Name(name),
        };
        self.push(tok);
    }

    fn string(&mut self) -> Result<(), String> {
        self.pos += 1;
        let mut out = String::new();
        loop {
            let Some(c) = self.peek(0) else {
                return self.err("non-terminated string");
            };
            self.pos += 1;
            match c {
                '"' => break,
                '\n' => return self.err("non-terminated string"),
                '\\' => {
                    let Some(n) = self.peek(0) else {
                        return self.err("non-terminated string");
                    };
                    self.pos += 1;
                    match n {
                        '\n' => self.line += 1,
                        _ => push_escape(n, &self.chars, &mut self.pos, &mut out),
                    }
                }
                c => out.push(c),
            }
        }
        self.push(Tok::Str(Rc::from(out)));
        Ok(())
    }

    fn regex(&mut self) -> Result<(), String> {
        self.pos += 1;
        let mut out = String::new();
        let mut in_bracket = false;
        loop {
            let Some(c) = self.peek(0) else {
                return self.err("non-terminated regular expression");
            };
            self.pos += 1;
            match c {
                '\n' => return self.err("non-terminated regular expression"),
                '/' if !in_bracket => break,
                '\\' => match self.peek(0) {
                    Some('/') => {
                        self.pos += 1;
                        out.push('/');
                    }
                    Some(n) => {
                        self.pos += 1;
                        out.push('\\');
                        out.push(n);
                    }
                    None => return self.err("non-terminated regular expression"),
                },
                '[' if !in_bracket => {
                    in_bracket = true;
                    out.push(c);
                    // A leading `^` and `]` belong to the set.
                    if self.peek(0) == Some('^') {
                        out.push('^');
                        self.pos += 1;
                    }
                    if self.peek(0) == Some(']') {
                        out.push(']');
                        self.pos += 1;
                    }
                }
                ']' if in_bracket => {
                    in_bracket = false;
                    out.push(c);
                }
                c => out.push(c),
            }
        }
        self.push(Tok::Ere(out));
        Ok(())
    }

    fn operator(&mut self) -> Result<(), String> {
        let c = self.chars[self.pos];
        let next = self.peek(1);
        let (tok, len) = match (c, next) {
            ('{', _) => (Tok::LBrace, 1),
            ('}', _) => (Tok::RBrace, 1),
            ('(', _) => (Tok::LParen, 1),
            (')', _) => (Tok::RParen, 1),
            ('[', _) => (Tok::LBracket, 1),
            (']', _) => (Tok::RBracket, 1),
            (';', _) => (Tok::Semi, 1),
            (',', _) => (Tok::Comma, 1),
            ('+', Some('+')) => (Tok::Incr, 2),
            ('+', Some('=')) => (Tok::AddAssign, 2),
            ('+', _) => (Tok::Plus, 1),
            ('-', Some('-')) => (Tok::Decr, 2),
            ('-', Some('=')) => (Tok::SubAssign, 2),
            ('-', _) => (Tok::Minus, 1),
            ('*', Some('*')) if self.peek(2) == Some('=') => (Tok::PowAssign, 3),
            ('*', Some('*')) => (Tok::Caret, 2),
            ('*', Some('=')) => (Tok::MulAssign, 2),
            ('*', _) => (Tok::Star, 1),
            ('/', Some('=')) => (Tok::DivAssign, 2),
            ('/', _) => (Tok::Slash, 1),
            ('%', Some('=')) => (Tok::ModAssign, 2),
            ('%', _) => (Tok::Percent, 1),
            ('^', Some('=')) => (Tok::PowAssign, 2),
            ('^', _) => (Tok::Caret, 1),
            ('!', Some('=')) => (Tok::Ne, 2),
            ('!', Some('~')) => (Tok::NoMatch, 2),
            ('!', _) => (Tok::Not, 1),
            ('>', Some('=')) => (Tok::Ge, 2),
            ('>', Some('>')) => (Tok::Append, 2),
            ('>', _) => (Tok::Gt, 1),
            ('<', Some('=')) => (Tok::Le, 2),
            ('<', _) => (Tok::Lt, 1),
            ('|', Some('|')) => (Tok::Or, 2),
            ('|', _) => (Tok::Pipe, 1),
            ('&', Some('&')) => (Tok::And, 2),
            ('?', _) => (Tok::Question, 1),
            (':', _) => (Tok::Colon, 1),
            ('~', _) => (Tok::Tilde, 1),
            ('$', _) => (Tok::Dollar, 1),
            ('=', Some('=')) => (Tok::Eq, 2),
            ('=', _) => (Tok::Assign, 1),
            _ => return self.err(&format!("unexpected character '{c}'")),
        };
        self.pos += len;
        self.push(tok);
        Ok(())
    }
}

/// Append the character for the escape `\n` (the backslash and `n` are already consumed;
/// `chars[*pos..]` is what follows). Unknown escapes keep the backslash so `"\."` still
/// reaches a regular expression as `\.`.
pub(super) fn push_escape(n: char, chars: &[char], pos: &mut usize, out: &mut String) {
    match n {
        'n' => out.push('\n'),
        't' => out.push('\t'),
        'r' => out.push('\r'),
        'a' => out.push('\x07'),
        'b' => out.push('\x08'),
        'f' => out.push('\x0c'),
        'v' => out.push('\x0b'),
        '\\' => out.push('\\'),
        '"' => out.push('"'),
        '/' => out.push('/'),
        '0'..='7' => {
            let mut value = n.to_digit(8).unwrap_or(0);
            let mut k = 0;
            while k < 2 {
                match chars.get(*pos + k).and_then(|d| d.to_digit(8)) {
                    Some(d) => value = value * 8 + d,
                    None => break,
                }
                k += 1;
            }
            *pos += k;
            out.push(char::from_u32(value).unwrap_or('\0'));
        }
        other => {
            out.push('\\');
            out.push(other);
        }
    }
}

/// Process escape sequences in a command-line value (`-v`, `-F`, `var=value`).
pub(super) fn unescape(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut pos = 0;
    while pos < chars.len() {
        let c = chars[pos];
        pos += 1;
        if c == '\\' && pos < chars.len() {
            let n = chars[pos];
            pos += 1;
            push_escape(n, &chars, &mut pos, &mut out);
        } else {
            out.push(c);
        }
    }
    out
}
