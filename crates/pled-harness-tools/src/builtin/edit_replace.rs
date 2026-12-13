//! The `old_string` forms of `edit` and `multi_edit`: one replacement applied to
//! a file's text in memory — exact first, then leniently (`edit_match`), or by
//! regex (`edit_regex`) — and a miss that teaches (`edit_teach`).
//!
//! The file's byte-order mark, dominant line ending and final-newline state are
//! read once and kept: matching runs on the body without the BOM, replacement
//! text is re-encoded with the file's line ending, and the BOM and the final
//! newline come back on [`FileText::render`].
//!
//! Pure: the caller decides how lenient a call may be (the ledger's "changed
//! since you read it" turns the loose strategies off) and reports the result.

use std::fmt::Write as _;

use super::edit_match::{self, Found, Hit, Leniency, Strategy, to_eol, to_lf};
use super::edit_teach;

/// A file's text split into what matching sees and what must survive it.
pub(crate) struct FileText {
    bom: bool,
    pub body: String,
    pub crlf: bool,
    final_newline: bool,
}

impl FileText {
    pub(crate) fn parse(content: &str) -> Self {
        let (bom, body) = match content.strip_prefix('\u{FEFF}') {
            Some(rest) => (true, rest),
            None => (false, content),
        };
        Self {
            bom,
            body: body.to_string(),
            crlf: dominant_crlf(body),
            final_newline: body.ends_with('\n'),
        }
    }

    pub(crate) fn render(&self) -> String {
        let mut out = String::with_capacity(self.body.len() + 3);
        if self.bom {
            out.push('\u{FEFF}');
        }
        out.push_str(&self.body);
        if self.final_newline && !out.is_empty() && !out.ends_with('\n') {
            out.push_str(if self.crlf { "\r\n" } else { "\n" });
        }
        out
    }
}

/// CRLF when at least half the lines end that way.
pub(crate) fn dominant_crlf(body: &str) -> bool {
    let crlf = body.matches("\r\n").count();
    crlf > 0 && crlf * 2 >= body.matches('\n').count()
}

/// One replacement as the call states it. `occurrence` (1-based, validated by
/// the caller) picks one of several matches; `replace_all` takes them all.
#[derive(Clone, Copy)]
pub(crate) struct Replace<'a> {
    pub old: &'a str,
    pub new: &'a str,
    pub replace_all: bool,
    pub occurrence: Option<usize>,
    pub regex: bool,
}

/// What one replacement did.
#[derive(Debug)]
pub(crate) struct Replaced {
    pub count: usize,
    /// `2 replacement(s)`, `1 replacement(s) by indentation matching`.
    pub summary: String,
    /// What a lenient match forgave, for the model.
    pub note: Option<&'static str>,
    /// The model should see the change as applied (lenient match, regex).
    pub show_diff: bool,
}

#[derive(Debug)]
pub(crate) enum Miss {
    /// Nothing matched under the strategies allowed; [`not_found`] explains.
    NotFound,
    /// Matched, but not usably (ambiguous, past the last occurrence, an
    /// inconsistent indentation, a bad regex): the model-facing reason.
    Refused(String),
}

/// Apply `r` to `text` under `leniency`; on success `text.body` is the result.
/// `rel` names the file in messages.
pub(crate) fn apply(
    text: &mut FileText,
    r: Replace<'_>,
    leniency: Leniency,
    rel: &str,
) -> Result<Replaced, Miss> {
    if r.old.is_empty() {
        return Err(Miss::Refused("old_string cannot be empty".to_string()));
    }
    let (body, done) = if r.regex {
        super::edit_regex::replace(text, r, rel)?
    } else {
        replace_text(text, r, leniency, rel)?
    };
    text.body = body;
    Ok(done)
}

/// Why `r` matched nothing in `text`. `stale`: the loose strategies were off
/// because the agent has not seen the file as it is now.
pub(crate) fn not_found(text: &FileText, r: Replace<'_>, rel: &str, stale: bool) -> String {
    if r.regex {
        edit_teach::regex_not_found(rel, &text.body, r.old)
    } else {
        edit_teach::not_found(rel, &text.body, r.old, stale)
    }
}

fn replace_text(
    text: &FileText,
    r: Replace<'_>,
    leniency: Leniency,
    rel: &str,
) -> Result<(String, Replaced), Miss> {
    let new_lf = to_lf(r.new);
    let found = edit_match::find(&text.body, r.old, &new_lf, text.crlf, leniency)
        .map_err(|mismatch| Miss::Refused(edit_teach::indentation_mismatch(rel, &mismatch)))?;
    let Some(Found { strategy, hits }) = found else {
        return Err(Miss::NotFound);
    };
    let chosen = choose(&hits, r, rel, &text.body, strategy)?;
    let default_new = to_eol(&new_lf, text.crlf);
    let mut body = String::with_capacity(text.body.len() + r.new.len());
    let mut at = 0;
    for hit in &chosen {
        body.push_str(&text.body[at..hit.range.start]);
        body.push_str(hit.replacement.as_deref().unwrap_or(&default_new));
        at = hit.range.end;
    }
    body.push_str(&text.body[at..]);
    let mut summary = format!("{} replacement(s)", chosen.len());
    if strategy != Strategy::Exact {
        let _ = write!(summary, " by {} matching", strategy.label());
    }
    let note = strategy.note();
    Ok((
        body,
        Replaced {
            count: chosen.len(),
            summary,
            note,
            show_diff: note.is_some(),
        },
    ))
}

/// The hits `r` takes: the one `occurrence` names, all of them for
/// `replace_all`, or the only one; anything else is refused with every line.
fn choose<'h>(
    hits: &'h [Hit],
    r: Replace<'_>,
    rel: &str,
    body: &str,
    strategy: Strategy,
) -> Result<Vec<&'h Hit>, Miss> {
    match r.occurrence {
        Some(n) => hits
            .get(n.saturating_sub(1))
            .map(|hit| vec![hit])
            .ok_or_else(|| Miss::Refused(edit_teach::past_last("old_string", rel, n, body, hits))),
        None if r.replace_all || hits.len() == 1 => Ok(hits.iter().collect()),
        None => Err(Miss::Refused(edit_teach::ambiguous(
            "old_string",
            rel,
            Some(strategy),
            body,
            hits,
        ))),
    }
}

#[cfg(test)]
#[path = "edit_replace_tests.rs"]
mod edit_replace_tests;
