//! Shared text rendering primitives: markdown IR, syntax lexer, paced stream
//! buffer, shell command tokens and bounded unified diff generation.

pub mod bash;
mod diff;
pub mod markdown_ir;
mod stream;
pub mod syntax;

pub use diff::{DIFF_TIMEOUT, unified_diff};
pub use stream::RevealPacer;
