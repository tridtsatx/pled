//! Lexer of `cmd` and PowerShell command lines, into the simple commands they
//! run (the shape [`crate::shell::parse`] gives bash).
//!
//! Not bash: a backslash is a path separator, not an escape (`^` escapes in
//! `cmd`, the backtick in PowerShell), `'` quotes only in PowerShell, `&` runs
//! the next command in `cmd`, `%VAR%` and `$env:VAR` stay in the word. Grouping
//! (`(`, `)`, `{`, `}`) only separates commands, so what is inside a block or a
//! `$( )` is still found. Prefixes that are no command (`@`, `call`, `if exist
//! X`, `do`, PowerShell's `&`, `foreach`, `$x =`) are dropped. PowerShell is a
//! language: what cannot be seen on the line (`.Delete()`, `iex $x`) is the
//! caller's to flag.

use super::Dialect;
use crate::shell::{Redirect, SimpleCommand};
use crate::tokenize::{Token, UNTERMINATED};

/// The simple commands of a line.
#[derive(Debug, Default)]
pub(crate) struct Parsed {
    pub(crate) commands: Vec<SimpleCommand>,
    /// Why the line cannot be read statically; empty when it can.
    pub(crate) unresolved: Vec<&'static str>,
}

/// Words that open a PowerShell statement without being a command.
const PS_KEYWORDS: &[&str] = &[
    "if", "elseif", "else", "foreach", "for", "while", "until", "do", "switch", "try", "catch",
    "finally", "trap", "function", "filter", "begin", "process", "end", "param", "return", "throw",
    "break", "continue", "in",
];

pub(crate) fn parse(dialect: Dialect, source: &str) -> Parsed {
    let mut lexer = Lexer {
        dialect,
        chars: source.chars().collect(),
        pos: 0,
        word: None,
        command: SimpleCommand::default(),
        call: false,
        pending: None,
        out: Parsed::default(),
    };
    lexer.run();
    lexer.out
}

struct Lexer {
    dialect: Dialect,
    chars: Vec<char>,
    pos: usize,
    /// The word being read; `Some("")` for an empty quoted word.
    word: Option<String>,
    command: SimpleCommand,
    /// PowerShell's `&` / `.` came first: the next word is run, whatever it is.
    call: bool,
    /// A redirection operator waiting for its file.
    pending: Option<String>,
    out: Parsed,
}

impl Lexer {
    fn powershell(&self) -> bool {
        self.dialect == Dialect::PowerShell
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += 1;
        Some(c)
    }

    fn push(&mut self, c: char) {
        self.word.get_or_insert_with(String::new).push(c);
    }

    fn run(&mut self) {
        while let Some(c) = self.bump() {
            match c {
                '"' => self.quoted('"'),
                '\'' if self.powershell() => self.quoted('\''),
                '^' if !self.powershell() => self.escaped(),
                '`' if self.powershell() => self.escaped(),
                ' ' | '\t' | '\r' => self.end_word(),
                '\n' => {
                    self.end_word();
                    self.end_command(false);
                }
                '#' if self.powershell() && self.word.is_none() => {
                    while self.peek().is_some_and(|c| c != '\n') {
                        self.pos += 1;
                    }
                }
                '>' | '<' => self.redirect(c),
                '|' => {
                    self.end_word();
                    let doubled = self.peek() == Some('|');
                    if doubled {
                        self.pos += 1;
                    }
                    self.end_command(!doubled);
                }
                ';' if self.powershell() => {
                    self.end_word();
                    self.end_command(false);
                }
                '&' => self.ampersand(),
                '(' | ')' | '{' | '}' if self.powershell() || matches!(c, '(' | ')') => {
                    self.end_word();
                    self.end_command(false);
                }
                '%' if !self.powershell() => self.cmd_variable(),
                _ => self.push(c),
            }
        }
        self.end_word();
        self.end_command(false);
    }

    /// `^x` (cmd) or `` `x `` (PowerShell): `x` is a plain character; at the
    /// end of a line it continues the line.
    fn escaped(&mut self) {
        match self.bump() {
            Some('\n') | None => {}
            Some('\r') if self.peek() == Some('\n') => self.pos += 1,
            Some(c) => self.push(c),
        }
    }

    /// A quoted run up to the closing `quote`; a doubled quote is the quote.
    fn quoted(&mut self, quote: char) {
        self.word.get_or_insert_with(String::new);
        loop {
            match self.bump() {
                None => {
                    self.out.unresolved.push(UNTERMINATED);
                    return;
                }
                Some(c) if c == quote => {
                    if self.peek() == Some(quote) {
                        self.pos += 1;
                        self.push(quote);
                    } else {
                        return;
                    }
                }
                Some('`') if quote == '"' && self.powershell() => {
                    if let Some(escaped) = self.bump() {
                        self.push(escaped);
                    }
                }
                Some(c) => self.push(c),
            }
        }
    }

    /// `%NAME%` is one piece, even with `(x86)` in it; a lone `%` is a character.
    fn cmd_variable(&mut self) {
        let close = self.chars[self.pos..]
            .iter()
            .position(|c| c.is_whitespace() || *c == '%')
            .filter(|at| self.chars[self.pos + at] == '%');
        self.push('%');
        if let Some(at) = close {
            for _ in 0..=at {
                let c = self.chars[self.pos];
                self.pos += 1;
                self.push(c);
            }
        }
    }

    /// `&&` and `&` separate commands; PowerShell's `&` in front of one runs it.
    fn ampersand(&mut self) {
        let doubled = self.peek() == Some('&');
        if doubled {
            self.pos += 1;
        }
        let starts_command = self.word.is_none() && self.command.words.is_empty();
        if self.powershell() && !doubled && starts_command {
            self.word = Some("&".to_string());
            return;
        }
        self.end_word();
        self.end_command(false);
    }

    /// `>`, `>>`, `2>`, `*>`, `2>&1`, `<`.
    fn redirect(&mut self, first: char) {
        let fd = match self.word.take() {
            Some(word) if word.chars().all(|c| c.is_ascii_digit() || c == '*') => word,
            other => {
                self.word = other;
                self.end_word();
                String::new()
            }
        };
        let mut op = format!("{fd}{first}");
        if first == '>' && self.peek() == Some('>') {
            self.pos += 1;
            op.push('>');
        }
        if first == '>' && self.peek() == Some('&') {
            // `>&1`: a descriptor copy, no file.
            self.pos += 1;
            op.push('&');
            while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '-') {
                let c = self.bump().unwrap_or('-');
                op.push(c);
            }
            self.command.redirects.push(Redirect {
                op,
                target: None,
                heredoc_body: None,
            });
            return;
        }
        self.flush_redirect();
        self.pending = Some(op);
    }

    fn flush_redirect(&mut self) {
        if let Some(op) = self.pending.take() {
            self.command.redirects.push(Redirect {
                op,
                target: None,
                heredoc_body: None,
            });
        }
    }

    fn end_word(&mut self) {
        let Some(word) = self.word.take() else {
            return;
        };
        if let Some(op) = self.pending.take() {
            self.command.redirects.push(Redirect {
                op,
                target: Some(Token::word(word)),
                heredoc_body: None,
            });
            return;
        }
        let at_start = self.command.words.is_empty();
        if self.powershell() && at_start && !self.call && matches!(word.as_str(), "&" | ".") {
            self.call = true;
            return;
        }
        self.command.words.push(Token::word(word));
    }

    fn end_command(&mut self, pipe: bool) {
        self.flush_redirect();
        let mut command = std::mem::take(&mut self.command);
        let call = std::mem::take(&mut self.call);
        if self.dialect == Dialect::PowerShell {
            strip_powershell(&mut command.words, call);
        } else {
            strip_cmd(&mut command.words);
        }
        if !command.words.is_empty() || !command.redirects.is_empty() {
            self.out.commands.push(command);
        }
        self.command.receives_pipe = pipe;
    }
}

fn lower(token: &Token) -> String {
    token.text.to_ascii_lowercase()
}

/// `cmd` words that precede the command: `@`, `call`, `do`, `else`, an `if`
/// condition. A `rem` line is a comment.
fn strip_cmd(words: &mut Vec<Token>) {
    while let Some(first) = words.first() {
        let name = lower(first);
        if let Some(bare) = name.strip_prefix('@') {
            if bare.is_empty() {
                words.remove(0);
            } else {
                words[0].text.remove(0);
            }
        } else if matches!(name.as_str(), "call" | "do" | "else") {
            words.remove(0);
        } else if name == "rem" {
            words.clear();
        } else if name == "if" {
            words.remove(0);
            skip_if_condition(words);
        } else {
            return;
        }
    }
}

/// The condition of a `cmd` `if`: `[/i] [not]`, then `exist X`, `defined X`,
/// `errorlevel N`, `A==B`, `A == B` or `A EQU B`.
fn skip_if_condition(words: &mut Vec<Token>) {
    while words
        .first()
        .is_some_and(|w| matches!(lower(w).as_str(), "/i" | "not"))
    {
        words.remove(0);
    }
    let Some(first) = words.first() else {
        return;
    };
    let name = lower(first);
    let count = if matches!(
        name.as_str(),
        "exist" | "defined" | "errorlevel" | "cmdextversion"
    ) {
        2
    } else if name.contains("==") {
        1
    } else if words.get(1).is_some_and(|op| {
        matches!(
            lower(op).as_str(),
            "==" | "equ" | "neq" | "lss" | "leq" | "gtr" | "geq"
        )
    }) {
        3
    } else {
        1
    };
    words.drain(..count.min(words.len()));
}

/// PowerShell statements that are no command: keywords, `$x =` assignments
/// (the value is the command), expressions (`$a -eq 1`, `[IO.File]::…`).
fn strip_powershell(words: &mut Vec<Token>, call: bool) {
    while let Some(first) = words.first() {
        let text = first.text.as_str();
        if !call && PS_KEYWORDS.contains(&lower(first).as_str()) {
            words.remove(0);
        } else if !call
            && text.starts_with('$')
            && words.get(1).is_some_and(|w| is_assignment(&w.text))
        {
            words.drain(..2);
        } else if !call
            && text.starts_with('$')
            && let Some((_, value)) = text.split_once('=')
        {
            let value = value.to_string();
            words.remove(0);
            if !value.is_empty() {
                words.insert(0, Token::word(value));
            }
        } else if !call && text.starts_with(['$', '[', '@']) {
            words.clear();
        } else {
            return;
        }
    }
}

fn is_assignment(word: &str) -> bool {
    matches!(word, "=" | "+=" | "-=" | "*=" | "/=")
}
