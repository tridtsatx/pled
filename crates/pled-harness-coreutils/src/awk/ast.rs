//! Syntax tree. Variables are resolved to slots while parsing.

use std::rc::Rc;

use regex::Regex;

use super::lex::Builtin;

/// Predefined variables occupy the first global slots.
pub(super) const NF: usize = 0;
pub(super) const NR: usize = 1;
pub(super) const FNR: usize = 2;
pub(super) const FS: usize = 3;
pub(super) const OFS: usize = 4;
pub(super) const ORS: usize = 5;
pub(super) const RS: usize = 6;
pub(super) const SUBSEP: usize = 7;
pub(super) const CONVFMT: usize = 8;
pub(super) const OFMT: usize = 9;
pub(super) const RSTART: usize = 10;
pub(super) const RLENGTH: usize = 11;
pub(super) const FILENAME: usize = 12;
pub(super) const ENVIRON: usize = 13;
pub(super) const ARGC: usize = 14;
pub(super) const ARGV: usize = 15;
pub(super) const SPECIALS: [&str; 16] = [
    "NF", "NR", "FNR", "FS", "OFS", "ORS", "RS", "SUBSEP", "CONVFMT", "OFMT", "RSTART", "RLENGTH",
    "FILENAME", "ENVIRON", "ARGC", "ARGV",
];

#[derive(Clone, Copy, Debug)]
pub(super) enum Var {
    Global(usize),
    Local(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CmpOp {
    Lt,
    Le,
    Eq,
    Ne,
    Gt,
    Ge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum UnOp {
    Neg,
    Plus,
    Not,
}

pub(super) enum GetSource {
    /// Plain `getline`: the main input.
    Main,
    /// `getline < file`.
    File(Box<Expr>),
    /// `cmd | getline`.
    Command(Box<Expr>),
}

pub(super) enum Expr {
    Num(f64),
    Str(Rc<str>),
    /// A regular expression literal; on its own it matches `$0`.
    Regex(Rc<Regex>),
    Var(Var),
    Field(Box<Expr>),
    Index(Var, Vec<Expr>),
    /// `lvalue = rhs` or `lvalue op= rhs`.
    Assign(Box<Expr>, Option<BinOp>, Box<Expr>),
    Cond(Box<Expr>, Box<Expr>, Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Cmp(CmpOp, Box<Expr>, Box<Expr>),
    /// `lhs ~ rhs`, negated for `!~`.
    Match(bool, Box<Expr>, Box<Expr>),
    Concat(Box<Expr>, Box<Expr>),
    In(Vec<Expr>, Var),
    Unary(UnOp, Box<Expr>),
    IncDec {
        target: Box<Expr>,
        delta: f64,
        prefix: bool,
    },
    Call(usize, Vec<Expr>),
    Builtin(Builtin, Vec<Expr>),
    Getline(GetSource, Option<Box<Expr>>),
}

pub(super) enum RedirectKind {
    Truncate,
    Append,
    Pipe,
}

pub(super) struct Redirect {
    pub kind: RedirectKind,
    pub target: Expr,
}

pub(super) enum Stmt {
    Expr(Expr),
    Print(Vec<Expr>, Option<Redirect>),
    Printf(Vec<Expr>, Option<Redirect>),
    If(Expr, Box<Stmt>, Option<Box<Stmt>>),
    While(Expr, Box<Stmt>),
    Do(Box<Stmt>, Expr),
    For(
        Option<Box<Stmt>>,
        Option<Expr>,
        Option<Box<Stmt>>,
        Box<Stmt>,
    ),
    ForIn(Var, Var, Box<Stmt>),
    Block(Vec<Stmt>),
    Next,
    NextFile,
    Exit(Option<Expr>),
    Return(Option<Expr>),
    Break,
    Continue,
    Delete(Var, Option<Vec<Expr>>),
}

pub(super) enum Pattern {
    Always,
    Expr(Expr),
    Range(Expr, Expr),
}

pub(super) struct Rule {
    pub pattern: Pattern,
    /// `None` prints `$0`.
    pub action: Option<Vec<Stmt>>,
}

pub(super) struct Func {
    pub name: String,
    pub nparams: usize,
    pub body: Vec<Stmt>,
}

pub(super) struct Program {
    pub begin: Vec<Vec<Stmt>>,
    pub end: Vec<Vec<Stmt>>,
    pub rules: Vec<Rule>,
    pub funcs: Vec<Func>,
    /// Global variable names by slot.
    pub globals: Vec<String>,
}
