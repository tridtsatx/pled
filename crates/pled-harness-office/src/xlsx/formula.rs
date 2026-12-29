//! Pure-Rust Excel formula parser and workbook evaluator for `.xlsx` cached values.
//!
//! Evaluates common formulas (arithmetic, comparisons, cell & range references including
//! `$A$1` and cross-sheet `Sheet1!A1:B2`, and common Excel functions) with bounded recursion
//! depth, step budget, and cycle detection so generated `.xlsx` files contain cached `<v>`
//! values alongside `<f>`.

use std::collections::HashMap;
use std::fmt;

use crate::ast::{WorkbookDateSystem, Worksheet};

#[path = "formula_eval.rs"]
mod eval;
#[path = "formula_fns.rs"]
mod fns;
#[path = "formula_lex.rs"]
mod lex;

#[cfg(test)]
#[path = "formula_tests.rs"]
mod formula_tests;

use self::lex::{Token, parse_a1, tokenize};

pub(crate) const MAX_PARSE_DEPTH: usize = 64;
pub(crate) const MAX_TOKENS: usize = 4_096;
pub(crate) const MAX_EVAL_DEPTH: usize = 64;
pub(crate) const MAX_EVAL_STEPS: usize = 200_000;
pub(crate) const MAX_RANGE_CELLS: usize = 100_000;

/// Standard Excel error values emitted into cached formula results (`t="e"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormulaError {
    Div0,
    Value,
    Ref,
    Name,
    Num,
    Cycle,
    NA,
}

impl FormulaError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Div0 => "#DIV/0!",
            Self::Value => "#VALUE!",
            Self::Ref => "#REF!",
            Self::Name => "#NAME?",
            Self::Num => "#NUM!",
            Self::Cycle => "#CYCLE!",
            Self::NA => "#N/A",
        }
    }

    pub(crate) fn from_literal(s: &str) -> Option<Self> {
        match s.to_ascii_uppercase().as_str() {
            "#DIV/0!" => Some(Self::Div0),
            "#VALUE!" => Some(Self::Value),
            "#REF!" => Some(Self::Ref),
            "#NAME?" => Some(Self::Name),
            "#NUM!" => Some(Self::Num),
            "#CYCLE!" => Some(Self::Cycle),
            "#N/A" => Some(Self::NA),
            _ => None,
        }
    }
}

impl fmt::Display for FormulaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Evaluated value of a spreadsheet cell or formula expression.
#[derive(Debug, Clone, PartialEq)]
pub enum FormulaValue {
    Empty,
    Number(f64),
    Text(String),
    Bool(bool),
    Error(FormulaError),
}

impl FormulaValue {
    /// Format a finite number cleanly for OOXML `<v>` and PDF display (`-0` -> `0`, ints without `.0`).
    pub fn format_number(n: f64) -> String {
        if !n.is_finite() {
            return FormulaError::Num.as_str().to_string();
        }
        let n = if n == 0.0 { 0.0 } else { n };
        if n.fract() == 0.0 && n.abs() < 1e15 {
            format!("{n:.0}")
        } else {
            format!("{n}")
        }
    }

    /// Format any evaluated value as display text (used in PDF rendering and `CONCAT`).
    pub fn to_display_string(&self) -> String {
        match self {
            Self::Empty => String::new(),
            Self::Number(n) => Self::format_number(*n),
            Self::Text(s) => s.clone(),
            Self::Bool(b) => if *b { "TRUE" } else { "FALSE" }.to_string(),
            Self::Error(e) => e.as_str().to_string(),
        }
    }
}

/// Coordinates of a formula cell `(sheet_idx, row_0, col_0)`.
pub type CellCoord = (usize, usize, usize);

/// Cached formula results keyed by `(sheet_idx, row_0, col_0)`.
pub type EvaluatedWorkbook = HashMap<CellCoord, FormulaValue>;

/// Evaluate every `type="formula"` cell across `worksheets`.
///
/// Returns an empty map immediately when no worksheet contains a formula cell,
/// preserving exact zero-overhead behavior for formula-free workbooks.
pub fn evaluate_workbook(
    worksheets: &[Worksheet],
    _date_system: Option<WorkbookDateSystem>,
) -> EvaluatedWorkbook {
    let has_formula = worksheets
        .iter()
        .flat_map(|s| s.rows.iter())
        .flat_map(|r| r.iter())
        .any(|c| c.kind == "formula");
    if !has_formula {
        return HashMap::new();
    }
    eval::evaluate_all(worksheets)
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CellRef {
    pub(crate) sheet: Option<String>,
    pub(crate) row: usize,
    pub(crate) col: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Concat,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnaryOp {
    Plus,
    Neg,
    Percent,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Expr {
    Number(f64),
    Text(String),
    Bool(bool),
    Error(FormulaError),
    Cell(CellRef),
    Range(CellRef, CellRef),
    Unary(UnaryOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
}

pub(crate) fn parse_formula(raw: &str) -> Result<Expr, FormulaError> {
    let trimmed = raw.trim();
    let src = trimmed.strip_prefix('=').unwrap_or(trimmed).trim();
    if src.is_empty() {
        return Err(FormulaError::Value);
    }
    let tokens = tokenize(src)?;
    let mut parser = Parser {
        tokens,
        pos: 0,
        depth: 0,
    };
    let expr = parser.parse_compare()?;
    if parser.pos != parser.tokens.len() {
        return Err(FormulaError::Value);
    }
    Ok(expr)
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    depth: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Token> {
        let tok = self.tokens.get(self.pos).cloned();
        if tok.is_some() {
            self.pos += 1;
        }
        tok
    }

    fn enter(&mut self) -> Result<(), FormulaError> {
        self.depth += 1;
        if self.depth > MAX_PARSE_DEPTH {
            return Err(FormulaError::Value);
        }
        Ok(())
    }

    fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    fn parse_compare(&mut self) -> Result<Expr, FormulaError> {
        let mut lhs = self.parse_concat()?;
        loop {
            let op = match self.peek() {
                Some(Token::Eq) => BinOp::Eq,
                Some(Token::Ne) => BinOp::Ne,
                Some(Token::Lt) => BinOp::Lt,
                Some(Token::Le) => BinOp::Le,
                Some(Token::Gt) => BinOp::Gt,
                Some(Token::Ge) => BinOp::Ge,
                _ => break,
            };
            self.next();
            let rhs = self.parse_concat()?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_concat(&mut self) -> Result<Expr, FormulaError> {
        let mut lhs = self.parse_add()?;
        while matches!(self.peek(), Some(Token::Amp)) {
            self.next();
            let rhs = self.parse_add()?;
            lhs = Expr::Binary(BinOp::Concat, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_add(&mut self) -> Result<Expr, FormulaError> {
        let mut lhs = self.parse_mul()?;
        loop {
            let op = match self.peek() {
                Some(Token::Plus) => BinOp::Add,
                Some(Token::Minus) => BinOp::Sub,
                _ => break,
            };
            self.next();
            let rhs = self.parse_mul()?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_mul(&mut self) -> Result<Expr, FormulaError> {
        let mut lhs = self.parse_pow()?;
        loop {
            let op = match self.peek() {
                Some(Token::Star) => BinOp::Mul,
                Some(Token::Slash) => BinOp::Div,
                _ => break,
            };
            self.next();
            let rhs = self.parse_pow()?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_pow(&mut self) -> Result<Expr, FormulaError> {
        let mut lhs = self.parse_unary()?;
        // Excel evaluates `^` left-associatively: `2^3^2 == (2^3)^2 == 64`.
        while matches!(self.peek(), Some(Token::Caret)) {
            self.next();
            let rhs = self.parse_unary()?;
            lhs = Expr::Binary(BinOp::Pow, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<Expr, FormulaError> {
        match self.peek() {
            Some(Token::Plus) => {
                self.enter()?;
                self.next();
                let inner = self.parse_unary();
                self.leave();
                Ok(Expr::Unary(UnaryOp::Plus, Box::new(inner?)))
            }
            Some(Token::Minus) => {
                self.enter()?;
                self.next();
                let inner = self.parse_unary();
                self.leave();
                Ok(Expr::Unary(UnaryOp::Neg, Box::new(inner?)))
            }
            _ => self.parse_postfix(),
        }
    }

    fn parse_postfix(&mut self) -> Result<Expr, FormulaError> {
        let mut expr = self.parse_primary()?;
        while matches!(self.peek(), Some(Token::Percent)) {
            self.next();
            expr = Expr::Unary(UnaryOp::Percent, Box::new(expr));
        }
        Ok(expr)
    }

    fn parse_primary(&mut self) -> Result<Expr, FormulaError> {
        match self.next() {
            Some(Token::Number(n)) => Ok(Expr::Number(n)),
            Some(Token::Text(s)) => Ok(Expr::Text(s)),
            Some(Token::Error(e)) => Ok(Expr::Error(e)),
            Some(Token::LParen) => {
                self.enter()?;
                let inner = self.parse_compare();
                self.leave();
                let inner = inner?;
                if !matches!(self.next(), Some(Token::RParen)) {
                    return Err(FormulaError::Value);
                }
                Ok(inner)
            }
            Some(Token::SheetPrefix(sheet)) => self.parse_ref_or_range(Some(sheet)),
            Some(Token::Ident(name)) => {
                if matches!(self.peek(), Some(Token::LParen)) {
                    self.parse_call(name)
                } else if name.eq_ignore_ascii_case("TRUE") {
                    Ok(Expr::Bool(true))
                } else if name.eq_ignore_ascii_case("FALSE") {
                    Ok(Expr::Bool(false))
                } else {
                    let (row, col) = parse_a1(&name).ok_or(FormulaError::Name)?;
                    self.maybe_range(CellRef {
                        sheet: None,
                        row,
                        col,
                    })
                }
            }
            _ => Err(FormulaError::Value),
        }
    }

    fn parse_ref_or_range(&mut self, sheet: Option<String>) -> Result<Expr, FormulaError> {
        let Some(Token::Ident(cell_tok)) = self.next() else {
            return Err(FormulaError::Ref);
        };
        let (row, col) = parse_a1(&cell_tok).ok_or(FormulaError::Ref)?;
        self.maybe_range(CellRef { sheet, row, col })
    }

    fn maybe_range(&mut self, start: CellRef) -> Result<Expr, FormulaError> {
        if !matches!(self.peek(), Some(Token::Colon)) {
            return Ok(Expr::Cell(start));
        }
        self.next();
        let end_sheet = match self.peek() {
            Some(Token::SheetPrefix(_)) => match self.next() {
                Some(Token::SheetPrefix(s)) => Some(s),
                _ => return Err(FormulaError::Ref),
            },
            _ => start.sheet.clone(),
        };
        let Some(Token::Ident(end_tok)) = self.next() else {
            return Err(FormulaError::Ref);
        };
        let (row, col) = parse_a1(&end_tok).ok_or(FormulaError::Ref)?;
        Ok(Expr::Range(
            start,
            CellRef {
                sheet: end_sheet,
                row,
                col,
            },
        ))
    }

    fn parse_call(&mut self, name: String) -> Result<Expr, FormulaError> {
        self.enter()?;
        self.next(); // consume '('
        let mut args = Vec::new();
        if !matches!(self.peek(), Some(Token::RParen)) {
            loop {
                if matches!(self.peek(), Some(Token::Comma | Token::RParen)) {
                    args.push(Expr::Text(String::new()));
                } else {
                    args.push(self.parse_compare()?);
                }
                match self.next() {
                    Some(Token::Comma) => continue,
                    Some(Token::RParen) => break,
                    _ => {
                        self.leave();
                        return Err(FormulaError::Value);
                    }
                }
            }
        } else {
            self.next();
        }
        self.leave();
        Ok(Expr::Call(name.to_ascii_uppercase(), args))
    }
}
