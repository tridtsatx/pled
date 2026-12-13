//! Parser: statements.

use super::ast::{Expr, Redirect, RedirectKind, Stmt};
use super::lex::Tok;
use super::parse::{PResult, Parser};

impl Parser {
    // ---- statements ----

    pub(super) fn block(&mut self) -> PResult<Vec<Stmt>> {
        self.expect(Tok::LBrace, "`{`")?;
        self.enter()?;
        let mut stmts = Vec::new();
        loop {
            self.skip_terminators();
            if self.eat(&Tok::RBrace) {
                break;
            }
            if *self.peek() == Tok::Eof {
                return self.err("missing `}`");
            }
            stmts.push(self.statement()?);
        }
        self.leave();
        Ok(stmts)
    }

    /// A statement used as a body: newlines may precede it.
    fn body(&mut self) -> PResult<Box<Stmt>> {
        self.skip_newlines();
        Ok(Box::new(self.statement()?))
    }

    fn statement(&mut self) -> PResult<Stmt> {
        self.enter()?;
        let stmt = self.statement_inner();
        self.leave();
        stmt
    }

    fn statement_inner(&mut self) -> PResult<Stmt> {
        match self.peek() {
            Tok::LBrace => Ok(Stmt::Block(self.block()?)),
            Tok::Semi => {
                self.advance();
                Ok(Stmt::Block(Vec::new()))
            }
            Tok::If => {
                self.advance();
                self.expect(Tok::LParen, "`(`")?;
                let cond = self.expr()?;
                self.expect(Tok::RParen, "`)`")?;
                let then = self.body()?;
                let save = self.pos;
                self.skip_terminators();
                if self.eat(&Tok::Else) {
                    Ok(Stmt::If(cond, then, Some(self.body()?)))
                } else {
                    self.pos = save;
                    Ok(Stmt::If(cond, then, None))
                }
            }
            Tok::While => {
                self.advance();
                self.expect(Tok::LParen, "`(`")?;
                let cond = self.expr()?;
                self.expect(Tok::RParen, "`)`")?;
                if self.eat(&Tok::Semi) {
                    return Ok(Stmt::While(cond, Box::new(Stmt::Block(Vec::new()))));
                }
                Ok(Stmt::While(cond, self.body()?))
            }
            Tok::Do => {
                self.advance();
                let body = self.body()?;
                self.skip_terminators();
                if !self.eat(&Tok::While) {
                    return self.err("expected `while` after `do` body");
                }
                self.expect(Tok::LParen, "`(`")?;
                let cond = self.expr()?;
                self.expect(Tok::RParen, "`)`")?;
                self.end_simple()?;
                Ok(Stmt::Do(body, cond))
            }
            Tok::For => self.for_statement(),
            _ => {
                let stmt = self.simple_statement()?;
                self.end_simple()?;
                Ok(stmt)
            }
        }
    }

    fn for_statement(&mut self) -> PResult<Stmt> {
        self.advance();
        self.expect(Tok::LParen, "`(`")?;
        if let (Tok::Name(k), Tok::In, Tok::Name(a), Tok::RParen) = (
            self.peek().clone(),
            self.peek_at(1).clone(),
            self.peek_at(2).clone(),
            self.peek_at(3).clone(),
        ) {
            self.pos += 4;
            let key = self.resolve_var(&k);
            let array = self.resolve_var(&a);
            return Ok(Stmt::ForIn(key, array, self.body()?));
        }
        let init = if *self.peek() == Tok::Semi {
            None
        } else {
            Some(Box::new(self.simple_statement()?))
        };
        self.expect(Tok::Semi, "`;`")?;
        self.skip_newlines();
        let cond = if *self.peek() == Tok::Semi {
            None
        } else {
            Some(self.expr()?)
        };
        self.expect(Tok::Semi, "`;`")?;
        self.skip_newlines();
        let step = if *self.peek() == Tok::RParen {
            None
        } else {
            Some(Box::new(self.simple_statement()?))
        };
        self.expect(Tok::RParen, "`)`")?;
        if self.eat(&Tok::Semi) {
            return Ok(Stmt::For(
                init,
                cond,
                step,
                Box::new(Stmt::Block(Vec::new())),
            ));
        }
        Ok(Stmt::For(init, cond, step, self.body()?))
    }

    /// The end of a simple statement: `;`, a newline, or a closing `}` (left in place).
    fn end_simple(&mut self) -> PResult<()> {
        match self.peek() {
            Tok::Semi | Tok::Newline => {
                self.advance();
                Ok(())
            }
            Tok::RBrace | Tok::Eof => Ok(()),
            _ => self.unexpected(),
        }
    }

    fn at_terminator(&self) -> bool {
        matches!(
            self.peek(),
            Tok::Semi | Tok::Newline | Tok::RBrace | Tok::Eof
        )
    }

    fn simple_statement(&mut self) -> PResult<Stmt> {
        match self.peek() {
            Tok::Break => {
                self.advance();
                Ok(Stmt::Break)
            }
            Tok::Continue => {
                self.advance();
                Ok(Stmt::Continue)
            }
            Tok::Next => {
                self.advance();
                Ok(Stmt::Next)
            }
            Tok::NextFile => {
                self.advance();
                Ok(Stmt::NextFile)
            }
            Tok::Exit => {
                self.advance();
                Ok(Stmt::Exit(if self.at_terminator() {
                    None
                } else {
                    Some(self.expr()?)
                }))
            }
            Tok::Return => {
                if self.locals.is_none() {
                    return self.err("`return` outside a function");
                }
                self.advance();
                Ok(Stmt::Return(if self.at_terminator() {
                    None
                } else {
                    Some(self.expr()?)
                }))
            }
            Tok::Delete => {
                self.advance();
                let Tok::Name(name) = self.advance() else {
                    return self.err("expected an array name after `delete`");
                };
                let array = self.resolve_var(&name);
                if self.eat(&Tok::LBracket) {
                    let subs = self.expr_list(&Tok::RBracket)?;
                    self.expect(Tok::RBracket, "`]`")?;
                    Ok(Stmt::Delete(array, Some(subs)))
                } else {
                    Ok(Stmt::Delete(array, None))
                }
            }
            Tok::Print => {
                self.advance();
                let (args, redirect) = self.print_args()?;
                Ok(Stmt::Print(args, redirect))
            }
            Tok::Printf => {
                self.advance();
                let (args, redirect) = self.print_args()?;
                if args.is_empty() {
                    return self.err("printf requires a format");
                }
                Ok(Stmt::Printf(args, redirect))
            }
            _ => Ok(Stmt::Expr(self.expr()?)),
        }
    }

    fn at_print_end(&self) -> bool {
        self.at_terminator() || matches!(self.peek(), Tok::Gt | Tok::Append | Tok::Pipe)
    }

    fn print_args(&mut self) -> PResult<(Vec<Expr>, Option<Redirect>)> {
        let saved = std::mem::replace(&mut self.no_gt, true);
        let result = self.print_args_inner();
        self.no_gt = saved;
        result
    }

    fn print_args_inner(&mut self) -> PResult<(Vec<Expr>, Option<Redirect>)> {
        let mut args = Vec::new();
        if !self.at_print_end() {
            // `print (a, b) > "f"`: a parenthesized list, unless more expression follows.
            let mut grouped = false;
            if *self.peek() == Tok::LParen {
                let save = self.pos;
                self.advance();
                self.no_gt = false;
                let list = self.expr_list(&Tok::RParen);
                self.no_gt = true;
                if let Ok(list) = list
                    && self.eat(&Tok::RParen)
                    && self.at_print_end()
                {
                    args = list;
                    grouped = true;
                } else {
                    self.pos = save;
                }
            }
            if !grouped {
                args = self.expr_list(&Tok::Eof)?;
            }
        }
        let kind = match self.peek() {
            Tok::Gt => RedirectKind::Truncate,
            Tok::Append => RedirectKind::Append,
            Tok::Pipe => RedirectKind::Pipe,
            _ => return Ok((args, None)),
        };
        self.advance();
        let target = self.concat()?;
        Ok((args, Some(Redirect { kind, target })))
    }
}
