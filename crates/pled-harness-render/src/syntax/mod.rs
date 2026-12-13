//! Syntax highlighting for diffs, fenced markdown blocks and file previews.
//!
//! One lexer (`Lexer`) serves all callers. It works line by line and keeps a
//! single piece of state between lines — whether an unterminated block
//! comment / multiline string / YAML scalar is still open — so a diff hunk or
//! a file fragment highlights without the rest of the file. Seven token kinds
//! let the frontend assign colours; unknown languages are `None`, never an error.

mod clike;
mod clike_langs;
mod code;
mod fragment;
mod lang;
mod lexer;
mod misc;
mod script;
mod web;

pub use lang::{Lang, detect_lang};
pub use lexer::{Lexer, MAX_LINE_CHARS, Token, TokenKind};
