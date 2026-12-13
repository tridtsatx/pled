//! `edit` with `regex: true`: Rust regex syntax, `^`/`$` per line, every group
//! reference in the replacement checked against the pattern, and the empty
//! "line" after a final newline never matched.

use std::fmt::Write as _;

use super::edit_match::{Hit, to_eol, to_lf};
use super::edit_replace::{FileText, Miss, Replace, Replaced};
use super::edit_teach;

/// Compiled-size bound on a model-supplied regex.
const REGEX_SIZE_LIMIT: usize = 4 << 20;
/// Match positions collected for a failure message (it lists at most 20).
const MAX_FAILURE_HITS: usize = 1_000;

/// A model-supplied pattern: `^`/`$` per line (CRLF-aware), size-bounded.
pub(crate) fn build_regex(pattern: &str) -> Result<regex::Regex, String> {
    regex::RegexBuilder::new(pattern)
        .multi_line(true)
        .crlf(true)
        .size_limit(REGEX_SIZE_LIMIT)
        .build()
        .map_err(|err| format!("invalid regex: {err}"))
}

/// `r.old` as a pattern, `r.new` as its replacement template. No match at
/// all is [`Miss::NotFound`] (the caller explains it).
pub(crate) fn replace(
    text: &FileText,
    r: Replace<'_>,
    rel: &str,
) -> Result<(String, Replaced), Miss> {
    let re = build_regex(r.old).map_err(Miss::Refused)?;
    let template = group_refs(r.new, &re).map_err(Miss::Refused)?;
    let template = to_eol(&to_lf(&template), text.crlf).into_owned();
    let body = &text.body;
    let mut matches = re
        .captures_iter(body)
        .filter(|caps| caps.get(0).is_some_and(|m| !phantom(body, &m)));
    let done = |count: usize, summary: String| Replaced {
        count,
        summary,
        note: None,
        show_diff: true,
    };
    if r.replace_all {
        let mut out = String::with_capacity(body.len());
        let (mut at, mut count) = (0, 0);
        for caps in matches {
            let Some(whole) = caps.get(0) else {
                continue;
            };
            out.push_str(&body[at..whole.start()]);
            caps.expand(&template, &mut out);
            at = whole.end();
            count += 1;
        }
        if count == 0 {
            return Err(Miss::NotFound);
        }
        out.push_str(&body[at..]);
        return Ok((out, done(count, format!("{count} replacement(s) by regex"))));
    }
    let pick = r.occurrence.unwrap_or(1).max(1);
    let Some(caps) = matches.nth(pick - 1) else {
        let hits = hits_of(&re, body);
        if hits.is_empty() {
            return Err(Miss::NotFound);
        }
        return Err(Miss::Refused(edit_teach::past_last(
            "pattern", rel, pick, body, &hits,
        )));
    };
    if r.occurrence.is_none() && matches.next().is_some() {
        return Err(Miss::Refused(edit_teach::ambiguous(
            "pattern",
            rel,
            None,
            body,
            &hits_of(&re, body),
        )));
    }
    let whole = caps.get(0).map(|m| m.range()).unwrap_or(0..0);
    let mut replacement = String::new();
    caps.expand(&template, &mut replacement);
    let mut out = String::with_capacity(body.len() + replacement.len());
    out.push_str(&body[..whole.start]);
    out.push_str(&replacement);
    out.push_str(&body[whole.end..]);
    Ok((out, done(1, "1 replacement(s) by regex".to_string())))
}

/// How many places `re` matches in `body` (the empty "line" after a final
/// newline not counted).
pub(crate) fn count(re: &regex::Regex, body: &str) -> usize {
    re.find_iter(body).filter(|m| !phantom(body, m)).count()
}

/// new_string as a replacement template for `re`, every group reference
/// checked: an unknown `$name` would silently expand to nothing (`$HOME` in a
/// shell line). sed's `\1`..`\9` become `${1}`..`${9}` (`\0` and other
/// backslashes stay text), a `$1` glued to a word becomes `${1}`, `$$` is a
/// literal `$`, and a `$` not starting a reference is kept literal.
fn group_refs(template: &str, re: &regex::Regex) -> Result<String, String> {
    let names: Vec<&str> = re.capture_names().flatten().collect();
    let groups = re.captures_len();
    let check = |name: &str, written: &str| -> Result<(), String> {
        let known = match name.parse::<usize>() {
            Ok(index) => index < groups,
            Err(_) => names.contains(&name),
        };
        if known {
            return Ok(());
        }
        let mut have: Vec<String> = (0..groups).map(|i| i.to_string()).collect();
        have.extend(names.iter().map(|n| n.to_string()));
        Err(format!(
            "new_string refers to `{written}`, but the pattern has no such group (it has: {}). \
             For a literal `$` write `$$`.",
            have.join(", ")
        ))
    };
    let is_name = |c: char| c == '_' || c.is_ascii_alphanumeric();
    let mut out = String::with_capacity(template.len() + 8);
    let mut chars = template.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let next = chars.peek().map(|&(_, n)| n);
        match (c, next) {
            ('\\', Some(d @ '1'..='9')) => {
                chars.next();
                check(&d.to_string(), &format!("\\{d}"))?;
                let _ = write!(out, "${{{d}}}");
            }
            ('$', Some('$')) => {
                chars.next();
                out.push_str("$$");
            }
            ('$', Some('{')) => {
                let rest = &template[at + 2..];
                let Some(close) = rest.find('}') else {
                    out.push_str("$$");
                    continue;
                };
                let name = &rest[..close];
                check(name, &format!("${{{name}}}"))?;
                let _ = write!(out, "${{{name}}}");
                // Past the `}` at byte `at + 2 + close`.
                while chars.next_if(|&(i, _)| i <= at + 2 + close).is_some() {}
            }
            ('$', Some(d)) if d.is_ascii_digit() => {
                let mut digits = String::new();
                while let Some((_, d)) = chars.next_if(|&(_, d)| d.is_ascii_digit()) {
                    digits.push(d);
                }
                check(&digits, &format!("${digits}"))?;
                let _ = write!(out, "${{{digits}}}");
            }
            ('$', Some(n)) if is_name(n) => {
                let mut name = String::new();
                while let Some((_, n)) = chars.next_if(|&(_, n)| is_name(n)) {
                    name.push(n);
                }
                check(&name, &format!("${name}"))?;
                let _ = write!(out, "${{{name}}}");
            }
            ('$', _) => out.push_str("$$"),
            _ => out.push(c),
        }
    }
    Ok(out)
}

/// The empty "line" after a final newline: `(?m)^` and `$` match there, but
/// nobody writing `^` per line (as with sed) means a line the file lacks.
fn phantom(body: &str, m: &regex::Match<'_>) -> bool {
    m.is_empty() && m.start() == body.len() && body.ends_with('\n')
}

/// Match positions for a failure message.
fn hits_of(re: &regex::Regex, body: &str) -> Vec<Hit> {
    re.find_iter(body)
        .filter(|m| !phantom(body, m))
        .take(MAX_FAILURE_HITS)
        .map(|m| Hit {
            range: m.range(),
            replacement: None,
        })
        .collect()
}
