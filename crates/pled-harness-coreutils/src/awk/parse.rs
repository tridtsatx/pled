//! Parser: program structure and statements. Expressions are in `parse_expr`.

use std::collections::HashMap;

use super::ast::{Func, Pattern, Program, Rule, SPECIALS, Var};
use super::lex::{Tok, Token, lex};

/// Deepest nesting of statements and expressions accepted.
const MAX_DEPTH: u32 = 200;

pub(super) type PResult<T> = Result<T, String>;

pub(super) fn parse_program(source: &str) -> PResult<Program> {
    let mut parser = Parser::new(lex(source)?);
    parser.program()
}

struct FuncSlot {
    name: String,
    def: Option<Func>,
}

pub(super) struct Parser {
    pub(super) toks: Vec<Token>,
    pub(super) pos: usize,
    globals: Vec<String>,
    global_map: HashMap<String, usize>,
    funcs: Vec<FuncSlot>,
    func_map: HashMap<String, usize>,
    pub(super) locals: Option<HashMap<String, usize>>,
    depth: u32,
    /// Operands parsed so far; bounds the size (and so the drop depth) of the tree.
    pub(super) operands: u32,
    /// Inside `print` arguments a bare `>` is a redirection, not a comparison.
    pub(super) no_gt: bool,
}

impl Parser {
    fn new(toks: Vec<Token>) -> Self {
        let globals: Vec<String> = SPECIALS.iter().map(|s| s.to_string()).collect();
        let global_map = globals
            .iter()
            .cloned()
            .enumerate()
            .map(|(i, n)| (n, i))
            .collect();
        Self {
            toks,
            pos: 0,
            globals,
            global_map,
            funcs: Vec::new(),
            func_map: HashMap::new(),
            locals: None,
            depth: 0,
            operands: 0,
            no_gt: false,
        }
    }

    // ---- token helpers ----

    pub(super) fn peek(&self) -> &Tok {
        &self.toks[self.pos.min(self.toks.len() - 1)].tok
    }

    pub(super) fn peek_at(&self, ahead: usize) -> &Tok {
        &self.toks[(self.pos + ahead).min(self.toks.len() - 1)].tok
    }

    pub(super) fn advance(&mut self) -> Tok {
        let tok = self.peek().clone();
        if self.pos < self.toks.len() - 1 {
            self.pos += 1;
        }
        tok
    }

    pub(super) fn eat(&mut self, tok: &Tok) -> bool {
        if self.peek() == tok {
            self.advance();
            true
        } else {
            false
        }
    }

    pub(super) fn err<T>(&self, msg: &str) -> PResult<T> {
        let line = self.toks[self.pos.min(self.toks.len() - 1)].line;
        Err(format!("syntax error at source line {line}: {msg}"))
    }

    pub(super) fn unexpected<T>(&self) -> PResult<T> {
        let what = match self.peek() {
            Tok::Eof => "end of program".to_string(),
            Tok::Newline => "newline".to_string(),
            Tok::Name(n) | Tok::FuncName(n) => format!("`{n}`"),
            other => format!("{other:?}"),
        };
        self.err(&format!("unexpected {what}"))
    }

    pub(super) fn expect(&mut self, tok: Tok, what: &str) -> PResult<()> {
        if self.eat(&tok) {
            Ok(())
        } else {
            self.err(&format!("expected {what}"))
        }
    }

    pub(super) fn skip_newlines(&mut self) {
        while *self.peek() == Tok::Newline {
            self.advance();
        }
    }

    pub(super) fn skip_terminators(&mut self) {
        while matches!(self.peek(), Tok::Newline | Tok::Semi) {
            self.advance();
        }
    }

    pub(super) fn enter(&mut self) -> PResult<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return self.err("nesting too deep");
        }
        Ok(())
    }

    pub(super) fn leave(&mut self) {
        self.depth -= 1;
    }

    // ---- variables and functions ----

    pub(super) fn resolve_var(&mut self, name: &str) -> Var {
        if let Some(&i) = self.locals.as_ref().and_then(|l| l.get(name)) {
            return Var::Local(i);
        }
        if let Some(&i) = self.global_map.get(name) {
            return Var::Global(i);
        }
        self.globals.push(name.to_string());
        self.global_map
            .insert(name.to_string(), self.globals.len() - 1);
        Var::Global(self.globals.len() - 1)
    }

    pub(super) fn func_index(&mut self, name: &str) -> usize {
        if let Some(&i) = self.func_map.get(name) {
            return i;
        }
        self.funcs.push(FuncSlot {
            name: name.to_string(),
            def: None,
        });
        self.func_map.insert(name.to_string(), self.funcs.len() - 1);
        self.funcs.len() - 1
    }

    // ---- program ----

    fn program(&mut self) -> PResult<Program> {
        let mut begin = Vec::new();
        let mut end = Vec::new();
        let mut rules = Vec::new();
        loop {
            self.skip_terminators();
            match self.peek() {
                Tok::Eof => break,
                Tok::Function => self.function()?,
                Tok::Begin => {
                    self.advance();
                    self.skip_newlines();
                    if *self.peek() != Tok::LBrace {
                        return self.err("BEGIN requires an action");
                    }
                    begin.push(self.block()?);
                }
                Tok::End => {
                    self.advance();
                    self.skip_newlines();
                    if *self.peek() != Tok::LBrace {
                        return self.err("END requires an action");
                    }
                    end.push(self.block()?);
                }
                Tok::LBrace => {
                    let action = Some(self.block()?);
                    rules.push(Rule {
                        pattern: Pattern::Always,
                        action,
                    });
                }
                _ => {
                    let first = self.expr()?;
                    let pattern = if self.eat(&Tok::Comma) {
                        self.skip_newlines();
                        Pattern::Range(first, self.expr()?)
                    } else {
                        Pattern::Expr(first)
                    };
                    let action = if *self.peek() == Tok::LBrace {
                        Some(self.block()?)
                    } else {
                        None
                    };
                    rules.push(Rule { pattern, action });
                }
            }
        }
        let mut funcs = Vec::new();
        for slot in std::mem::take(&mut self.funcs) {
            match slot.def {
                Some(f) => funcs.push(f),
                None => {
                    return Err(format!("calling undefined function {}", slot.name));
                }
            }
        }
        Ok(Program {
            begin,
            end,
            rules,
            funcs,
            globals: std::mem::take(&mut self.globals),
        })
    }

    fn function(&mut self) -> PResult<()> {
        self.advance();
        let name = match self.advance() {
            Tok::Name(n) | Tok::FuncName(n) => n,
            _ => return self.err("expected function name"),
        };
        let index = self.func_index(&name);
        if self.funcs[index].def.is_some() {
            return self.err(&format!("function `{name}` redefined"));
        }
        self.expect(Tok::LParen, "`(`")?;
        let mut params = HashMap::new();
        self.skip_newlines();
        while let Tok::Name(p) = self.peek().clone() {
            self.advance();
            if params.insert(p.clone(), params.len()).is_some() {
                return self.err(&format!("duplicate parameter `{p}`"));
            }
            self.skip_newlines();
            if !self.eat(&Tok::Comma) {
                break;
            }
            self.skip_newlines();
        }
        self.expect(Tok::RParen, "`)`")?;
        self.skip_newlines();
        let nparams = params.len();
        self.locals = Some(params);
        let body = self.block();
        self.locals = None;
        self.funcs[index].def = Some(Func {
            name,
            nparams,
            body: body?,
        });
        Ok(())
    }
}
