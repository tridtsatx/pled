//! Parser: expressions, by precedence from loosest to tightest.

use std::rc::Rc;

use super::ast::{BinOp, CmpOp, Expr, GetSource, UnOp};
use super::lex::{Builtin, Tok};
use super::parse::{PResult, Parser};
use super::regex::compile;

/// Operands a program may contain.
const MAX_OPERANDS: u32 = 100_000;

fn is_lvalue(expr: &Expr) -> bool {
    matches!(expr, Expr::Var(_) | Expr::Field(_) | Expr::Index(..))
}

impl Parser {
    /// Comma separated expressions up to (not including) `closer`; may be empty.
    pub(super) fn expr_list(&mut self, closer: &Tok) -> PResult<Vec<Expr>> {
        let mut list = Vec::new();
        if self.peek() == closer {
            return Ok(list);
        }
        loop {
            list.push(self.expr()?);
            if !self.eat(&Tok::Comma) {
                return Ok(list);
            }
            self.skip_newlines();
        }
    }

    pub(super) fn expr(&mut self) -> PResult<Expr> {
        self.enter()?;
        let result = self.assignment();
        self.leave();
        result
    }

    fn assignment(&mut self) -> PResult<Expr> {
        let lhs = self.ternary()?;
        let op = match self.peek() {
            Tok::Assign => None,
            Tok::AddAssign => Some(BinOp::Add),
            Tok::SubAssign => Some(BinOp::Sub),
            Tok::MulAssign => Some(BinOp::Mul),
            Tok::DivAssign => Some(BinOp::Div),
            Tok::ModAssign => Some(BinOp::Mod),
            Tok::PowAssign => Some(BinOp::Pow),
            _ => return Ok(lhs),
        };
        if !is_lvalue(&lhs) {
            return self.err("assignment to a non-variable");
        }
        self.advance();
        self.skip_newlines();
        let rhs = self.expr()?;
        Ok(Expr::Assign(Box::new(lhs), op, Box::new(rhs)))
    }

    fn ternary(&mut self) -> PResult<Expr> {
        let cond = self.or()?;
        if !self.eat(&Tok::Question) {
            return Ok(cond);
        }
        self.skip_newlines();
        let yes = self.expr()?;
        self.skip_newlines();
        self.expect(Tok::Colon, "`:`")?;
        self.skip_newlines();
        let no = self.expr()?;
        Ok(Expr::Cond(Box::new(cond), Box::new(yes), Box::new(no)))
    }

    fn or(&mut self) -> PResult<Expr> {
        let mut left = self.and()?;
        while self.eat(&Tok::Or) {
            self.skip_newlines();
            left = Expr::Or(Box::new(left), Box::new(self.and()?));
        }
        Ok(left)
    }

    fn and(&mut self) -> PResult<Expr> {
        let mut left = self.in_expr()?;
        while self.eat(&Tok::And) {
            self.skip_newlines();
            left = Expr::And(Box::new(left), Box::new(self.in_expr()?));
        }
        Ok(left)
    }

    fn in_expr(&mut self) -> PResult<Expr> {
        let mut left = self.matching()?;
        while *self.peek() == Tok::In {
            self.advance();
            let Tok::Name(name) = self.advance() else {
                return self.err("expected an array name after `in`");
            };
            let array = self.resolve_var(&name);
            left = Expr::In(vec![left], array);
        }
        Ok(left)
    }

    fn matching(&mut self) -> PResult<Expr> {
        let mut left = self.comparison()?;
        loop {
            let negated = match self.peek() {
                Tok::Tilde => false,
                Tok::NoMatch => true,
                _ => return Ok(left),
            };
            self.advance();
            left = Expr::Match(negated, Box::new(left), Box::new(self.comparison()?));
        }
    }

    fn comparison(&mut self) -> PResult<Expr> {
        let mut left = self.concat()?;
        loop {
            if *self.peek() == Tok::Pipe && *self.peek_at(1) == Tok::Getline {
                self.pos += 2;
                let target = self.getline_target()?;
                left = Expr::Getline(GetSource::Command(Box::new(left)), target);
                continue;
            }
            let op = match self.peek() {
                Tok::Lt => CmpOp::Lt,
                Tok::Le => CmpOp::Le,
                Tok::Eq => CmpOp::Eq,
                Tok::Ne => CmpOp::Ne,
                Tok::Ge => CmpOp::Ge,
                Tok::Gt if !self.no_gt => CmpOp::Gt,
                _ => return Ok(left),
            };
            self.advance();
            left = Expr::Cmp(op, Box::new(left), Box::new(self.concat()?));
        }
    }

    fn starts_operand(&self) -> bool {
        matches!(
            self.peek(),
            Tok::Num(_)
                | Tok::Str(_)
                | Tok::Name(_)
                | Tok::FuncName(_)
                | Tok::Builtin(_)
                | Tok::Dollar
                | Tok::LParen
                | Tok::Incr
                | Tok::Decr
        )
    }

    pub(super) fn concat(&mut self) -> PResult<Expr> {
        let mut left = self.additive()?;
        while self.starts_operand() {
            left = Expr::Concat(Box::new(left), Box::new(self.additive()?));
        }
        Ok(left)
    }

    fn additive(&mut self) -> PResult<Expr> {
        let mut left = self.multiplicative()?;
        loop {
            let op = match self.peek() {
                Tok::Plus => BinOp::Add,
                Tok::Minus => BinOp::Sub,
                _ => return Ok(left),
            };
            self.advance();
            left = Expr::Binary(op, Box::new(left), Box::new(self.multiplicative()?));
        }
    }

    fn multiplicative(&mut self) -> PResult<Expr> {
        let mut left = self.unary()?;
        loop {
            let op = match self.peek() {
                Tok::Star => BinOp::Mul,
                Tok::Slash => BinOp::Div,
                Tok::Percent => BinOp::Mod,
                _ => return Ok(left),
            };
            self.advance();
            left = Expr::Binary(op, Box::new(left), Box::new(self.unary()?));
        }
    }

    fn unary(&mut self) -> PResult<Expr> {
        let op = match self.peek() {
            Tok::Not => UnOp::Not,
            Tok::Minus => UnOp::Neg,
            Tok::Plus => UnOp::Plus,
            _ => return self.power(),
        };
        self.advance();
        self.enter()?;
        let operand = self.unary();
        self.leave();
        Ok(Expr::Unary(op, Box::new(operand?)))
    }

    fn power(&mut self) -> PResult<Expr> {
        let base = self.postfix()?;
        if !self.eat(&Tok::Caret) {
            return Ok(base);
        }
        self.enter()?;
        // Right associative; the exponent may carry a sign: `2^-1`.
        let exponent = if self.eat(&Tok::Minus) {
            self.power().map(|e| Expr::Unary(UnOp::Neg, Box::new(e)))
        } else {
            self.eat(&Tok::Plus);
            self.power()
        };
        self.leave();
        Ok(Expr::Binary(
            BinOp::Pow,
            Box::new(base),
            Box::new(exponent?),
        ))
    }

    fn postfix(&mut self) -> PResult<Expr> {
        let expr = self.primary()?;
        if is_lvalue(&expr) {
            let delta = match self.peek() {
                Tok::Incr => 1.0,
                Tok::Decr => -1.0,
                _ => return Ok(expr),
            };
            self.advance();
            return Ok(Expr::IncDec {
                target: Box::new(expr),
                delta,
                prefix: false,
            });
        }
        Ok(expr)
    }

    fn primary(&mut self) -> PResult<Expr> {
        self.operands += 1;
        if self.operands > MAX_OPERANDS {
            return self.err("program too large");
        }
        match self.advance() {
            Tok::Num(n) => Ok(Expr::Num(n)),
            Tok::Str(s) => Ok(Expr::Str(s)),
            Tok::Ere(src) => match compile(&src) {
                Ok(re) => Ok(Expr::Regex(Rc::new(re))),
                Err(msg) => self.err(&msg),
            },
            Tok::LParen => self.grouping(),
            Tok::Dollar => self.field(),
            step @ (Tok::Incr | Tok::Decr) => {
                let delta = if step == Tok::Incr { 1.0 } else { -1.0 };
                let target = self.primary()?;
                if !is_lvalue(&target) {
                    return self.err("`++`/`--` needs a variable");
                }
                Ok(Expr::IncDec {
                    target: Box::new(target),
                    delta,
                    prefix: true,
                })
            }
            Tok::Name(name) => {
                let var = self.resolve_var(&name);
                if self.eat(&Tok::LBracket) {
                    let saved = std::mem::replace(&mut self.no_gt, false);
                    let subs = self.expr_list(&Tok::RBracket);
                    self.no_gt = saved;
                    let subs = subs?;
                    if subs.is_empty() {
                        return self.err("empty subscript");
                    }
                    self.expect(Tok::RBracket, "`]`")?;
                    Ok(Expr::Index(var, subs))
                } else {
                    Ok(Expr::Var(var))
                }
            }
            Tok::FuncName(name) => {
                let index = self.func_index(&name);
                let args = self.call_args()?;
                Ok(Expr::Call(index, args))
            }
            Tok::Builtin(b) => {
                if b == Builtin::Length && *self.peek() != Tok::LParen {
                    return Ok(Expr::Builtin(b, Vec::new()));
                }
                let args = self.call_args()?;
                Ok(Expr::Builtin(b, args))
            }
            Tok::Getline => {
                let target = self.getline_target()?;
                if self.eat(&Tok::Lt) {
                    let file = self.primary()?;
                    Ok(Expr::Getline(GetSource::File(Box::new(file)), target))
                } else {
                    Ok(Expr::Getline(GetSource::Main, target))
                }
            }
            _ => {
                self.pos -= 1;
                self.unexpected()
            }
        }
    }

    fn call_args(&mut self) -> PResult<Vec<Expr>> {
        self.expect(Tok::LParen, "`(`")?;
        let saved = std::mem::replace(&mut self.no_gt, false);
        self.skip_newlines();
        let args = self.expr_list(&Tok::RParen);
        self.no_gt = saved;
        let args = args?;
        self.skip_newlines();
        self.expect(Tok::RParen, "`)`")?;
        Ok(args)
    }

    /// After `(`: a parenthesized expression or a `(i, j) in array` subscript list.
    fn grouping(&mut self) -> PResult<Expr> {
        let saved = std::mem::replace(&mut self.no_gt, false);
        let list = self.expr_list(&Tok::RParen);
        self.no_gt = saved;
        let mut list = list?;
        self.expect(Tok::RParen, "`)`")?;
        match list.len() {
            0 => self.err("empty parentheses"),
            1 => Ok(list.remove(0)),
            _ => {
                if !self.eat(&Tok::In) {
                    return self.err("expected `in` after a parenthesized list");
                }
                let Tok::Name(name) = self.advance() else {
                    return self.err("expected an array name after `in`");
                };
                Ok(Expr::In(list, self.resolve_var(&name)))
            }
        }
    }

    /// The operand of `$`: `$NF`, `$(i+1)`, `$i++` is `($i)++`, `$++i`, `$-1`.
    fn field(&mut self) -> PResult<Expr> {
        let index = match self.peek() {
            Tok::Minus | Tok::Plus | Tok::Not => {
                let op = match self.advance() {
                    Tok::Minus => UnOp::Neg,
                    Tok::Plus => UnOp::Plus,
                    _ => UnOp::Not,
                };
                Expr::Unary(op, Box::new(self.field_operand()?))
            }
            _ => self.field_operand()?,
        };
        Ok(Expr::Field(Box::new(index)))
    }

    fn field_operand(&mut self) -> PResult<Expr> {
        self.enter()?;
        let operand = self.primary();
        self.leave();
        operand
    }

    /// The optional variable after `getline`.
    fn getline_target(&mut self) -> PResult<Option<Box<Expr>>> {
        match self.peek() {
            Tok::Name(_) | Tok::Dollar => {
                let target = self.primary()?;
                if !is_lvalue(&target) {
                    return self.err("`getline` needs a variable");
                }
                Ok(Some(Box::new(target)))
            }
            _ => Ok(None),
        }
    }
}
