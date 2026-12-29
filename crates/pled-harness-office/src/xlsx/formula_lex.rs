//! Tokenizer and A1 coordinate parser for Excel formulas.

use crate::ast::limits;

use super::{FormulaError, MAX_TOKENS};

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Token {
    Number(f64),
    Text(String),
    Error(FormulaError),
    Ident(String),
    SheetPrefix(String),
    Plus,
    Minus,
    Star,
    Slash,
    Caret,
    Amp,
    Percent,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    LParen,
    RParen,
    Comma,
    Colon,
}

pub(crate) fn tokenize(src: &str) -> Result<Vec<Token>, FormulaError> {
    let mut tokens = Vec::new();
    let mut chars = src.char_indices().peekable();
    while let Some((idx, ch)) = chars.next() {
        if tokens.len() >= MAX_TOKENS {
            return Err(FormulaError::Value);
        }
        if ch.is_whitespace() {
            continue;
        }
        let tok = match ch {
            '+' => Token::Plus,
            '-' => Token::Minus,
            '*' => Token::Star,
            '/' => Token::Slash,
            '^' => Token::Caret,
            '&' => Token::Amp,
            '%' => Token::Percent,
            '(' => Token::LParen,
            ')' => Token::RParen,
            ',' => Token::Comma,
            ':' => Token::Colon,
            '=' => Token::Eq,
            '<' => match chars.peek().map(|(_, c)| *c) {
                Some('=') => {
                    chars.next();
                    Token::Le
                }
                Some('>') => {
                    chars.next();
                    Token::Ne
                }
                _ => Token::Lt,
            },
            '>' => match chars.peek().map(|(_, c)| *c) {
                Some('=') => {
                    chars.next();
                    Token::Ge
                }
                _ => Token::Gt,
            },
            '"' => Token::Text(read_quoted(&mut chars, '"', FormulaError::Value)?),
            '\'' => {
                let name = read_quoted(&mut chars, '\'', FormulaError::Ref)?;
                if chars.peek().map(|(_, c)| *c) != Some('!') {
                    return Err(FormulaError::Ref);
                }
                chars.next();
                Token::SheetPrefix(name)
            }
            '#' => {
                let mut end = idx + ch.len_utf8();
                while let Some(&(i, c)) = chars.peek() {
                    if c.is_ascii_alphanumeric() || c == '/' || c == '!' || c == '?' {
                        end = i + c.len_utf8();
                        chars.next();
                        if c == '!' || c == '?' {
                            break;
                        }
                    } else {
                        break;
                    }
                }
                let err = FormulaError::from_literal(&src[idx..end]).ok_or(FormulaError::Value)?;
                Token::Error(err)
            }
            c if c.is_ascii_digit() || c == '.' => {
                let mut end = idx + c.len_utf8();
                let mut seen_dot = c == '.';
                let mut seen_exp = false;
                while let Some(&(i, next)) = chars.peek() {
                    if next.is_ascii_digit() {
                        end = i + next.len_utf8();
                        chars.next();
                    } else if next == '.' && !seen_dot && !seen_exp {
                        seen_dot = true;
                        end = i + next.len_utf8();
                        chars.next();
                    } else if matches!(next, 'e' | 'E') && !seen_exp {
                        seen_exp = true;
                        end = i + next.len_utf8();
                        chars.next();
                        if let Some(&(si, sign)) = chars.peek()
                            && matches!(sign, '+' | '-')
                        {
                            end = si + sign.len_utf8();
                            chars.next();
                        }
                    } else {
                        break;
                    }
                }
                let num: f64 = src[idx..end].parse().map_err(|_| FormulaError::Value)?;
                if !num.is_finite() {
                    return Err(FormulaError::Num);
                }
                Token::Number(num)
            }
            c if c.is_alphabetic() || c == '$' || c == '_' => {
                let mut end = idx + c.len_utf8();
                while let Some(&(i, next)) = chars.peek() {
                    if next.is_alphanumeric() || matches!(next, '$' | '_' | '.') {
                        end = i + next.len_utf8();
                        chars.next();
                    } else {
                        break;
                    }
                }
                let ident = &src[idx..end];
                if chars.peek().map(|(_, next)| *next) == Some('!') {
                    chars.next();
                    Token::SheetPrefix(ident.to_string())
                } else {
                    Token::Ident(ident.to_string())
                }
            }
            _ => return Err(FormulaError::Value),
        };
        tokens.push(tok);
    }
    Ok(tokens)
}

fn read_quoted(
    chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>,
    quote: char,
    err: FormulaError,
) -> Result<String, FormulaError> {
    let mut out = String::new();
    while let Some((_, c)) = chars.next() {
        if c == quote {
            if chars.peek().map(|(_, n)| *n) == Some(quote) {
                chars.next();
                out.push(quote);
            } else {
                return Ok(out);
            }
        } else {
            out.push(c);
        }
    }
    Err(err)
}

/// Parse an A1 cell coordinate (case-insensitive, optional `$` anchors) into 0-based `(row, col)`.
pub(crate) fn parse_a1(raw: &str) -> Option<(usize, usize)> {
    let s = raw.strip_prefix('$').unwrap_or(raw);
    let col_len = s.bytes().take_while(u8::is_ascii_alphabetic).count();
    if !(1..=3).contains(&col_len) {
        return None;
    }
    let col_str = &s[..col_len];
    let rest = &s[col_len..];
    let row_str = rest.strip_prefix('$').unwrap_or(rest);
    if row_str.is_empty()
        || row_str.len() > 7
        || row_str.starts_with('0')
        || !row_str.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let mut col = 0usize;
    for b in col_str.bytes() {
        let idx = usize::from(b.to_ascii_uppercase() - b'A' + 1);
        col = col.checked_mul(26)?.checked_add(idx)?;
    }
    let row: usize = row_str.parse().ok()?;
    if !(1..=limits::WORKBOOK_MAX_ROWS).contains(&row)
        || !(1..=limits::WORKBOOK_MAX_COLS).contains(&col)
    {
        return None;
    }
    Some((row - 1, col - 1))
}
