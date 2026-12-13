//! `~` and `$VAR` expansion of sandbox path entries. Pure: the environment is a
//! map the caller hands in.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ExpandError {
    #[error("environment variable ${0} is not set")]
    UnsetVar(String),
    #[error("environment variables are not allowed here")]
    VarsNotAllowed,
    #[error("unterminated '${{' in path")]
    Unterminated,
    #[error("relative path with no project to anchor it")]
    Relative,
}

/// Where an entry's names come from.
pub struct ExpandCtx<'a> {
    pub home: &'a Path,
    pub vars: &'a BTreeMap<String, String>,
    /// `$VAR` is expanded only in the user's own config; a repository file must
    /// not read the environment.
    pub allow_vars: bool,
    /// Anchor of relative entries (the project root); `None` refuses them.
    pub base: Option<&'a Path>,
}

/// Expand one already-validated entry into a path (not yet canonicalized).
pub fn expand_entry(raw: &str, ctx: &ExpandCtx<'_>) -> Result<PathBuf, ExpandError> {
    let entry = raw.trim();
    let expanded = if ctx.allow_vars {
        expand_vars(entry, ctx.vars)?
    } else if entry.starts_with('$') {
        // A `$` elsewhere is an ordinary character of a file name.
        return Err(ExpandError::VarsNotAllowed);
    } else {
        entry.to_owned()
    };
    let path = if expanded == "~" {
        ctx.home.to_path_buf()
    } else if let Some(rest) = expanded.strip_prefix("~/") {
        ctx.home.join(rest)
    } else {
        PathBuf::from(&expanded)
    };
    if path.is_absolute() {
        return Ok(path);
    }
    ctx.base
        .map(|base| base.join(path))
        .ok_or(ExpandError::Relative)
}

/// `$NAME` and `${NAME}` → value. `$` followed by anything else stays literal.
fn expand_vars(text: &str, vars: &BTreeMap<String, String>) -> Result<String, ExpandError> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let (name, tail) = if let Some(braced) = after.strip_prefix('{') {
            let end = braced.find('}').ok_or(ExpandError::Unterminated)?;
            (&braced[..end], &braced[end + 1..])
        } else {
            let len = after
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(after.len());
            (&after[..len], &after[len..])
        };
        if name.is_empty() {
            out.push('$');
            rest = after;
            continue;
        }
        match vars.get(name) {
            Some(value) if !value.is_empty() => out.push_str(value),
            _ => return Err(ExpandError::UnsetVar(name.to_owned())),
        }
        rest = tail;
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
#[path = "expand_tests.rs"]
mod expand_tests;
