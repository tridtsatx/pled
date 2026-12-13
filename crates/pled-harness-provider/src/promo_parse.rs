//! Reads promo windows out of a provider's public docs page.
//!
//! The page states them in a sentence: "Between 22:00 and 08:00 (UTC+8),
//! qwen3.8-max and qwen3.8-flash enjoy 60% off, and deepseek-v4-pro-0813 enjoy
//! 50% off." The reader is deliberately loose about everything around that:
//! HTML or Markdown markup, a zone named or not, any number of `<ids> ... N% off`
//! clauses after the one window. Whatever it cannot place it drops.

use pled_harness_types::Promo;

#[cfg(test)]
#[path = "promo_parse_tests.rs"]
mod promo_parse_tests;

/// Most windows read from one page: a page with more is not the one we mean.
pub(crate) const MAX_PROMOS: usize = 64;

/// A discount a page states for some models.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Stated {
    pub models: Vec<String>,
    pub percent: u8,
    pub from_min: u16,
    pub to_min: u16,
    /// The zone the page names (`UTC+8`), if it does.
    pub utc_offset_min: Option<i16>,
}

/// Every model's window the page states, in page order, as `(model, window)`.
/// `default_utc_offset_min` is the zone for a page that names none.
pub(crate) fn parse(page: &str, default_utc_offset_min: i16) -> Vec<(String, Promo)> {
    let mut out: Vec<(String, Promo)> = Vec::new();
    for stated in stated(page) {
        let promo = Promo {
            percent: stated.percent,
            from_min: stated.from_min,
            to_min: stated.to_min,
            utc_offset_min: stated.utc_offset_min.unwrap_or(default_utc_offset_min),
            note: String::new(),
        };
        if !promo.is_valid() {
            continue;
        }
        for model in stated.models {
            if out.len() < MAX_PROMOS && !out.iter().any(|(known, _)| *known == model) {
                out.push((model, promo.clone()));
            }
        }
    }
    out
}

/// The discount statements on the page.
pub(crate) fn stated(page: &str) -> Vec<Stated> {
    let text = strip_markup(page);
    let mut out = Vec::new();
    for sentence in sentences(&text) {
        let times = times(sentence);
        let (Some(&(from, _)), Some(&(to, to_end))) = (times.first(), times.get(1)) else {
            continue;
        };
        let offset = zone(sentence);
        let mut pending: Vec<String> = Vec::new();
        let mut words = words(&sentence[to_end..]).peekable();
        while let Some(word) = words.next() {
            if let Some(percent) = word.strip_suffix('%').and_then(|n| n.parse::<u8>().ok())
                && words
                    .peek()
                    .is_some_and(|next| next.eq_ignore_ascii_case("off"))
            {
                words.next();
                if !pending.is_empty() {
                    out.push(Stated {
                        models: std::mem::take(&mut pending),
                        percent,
                        from_min: from,
                        to_min: to,
                        utc_offset_min: offset,
                    });
                }
            } else if looks_like_model_id(word) {
                pending.push(word.to_string());
            }
        }
    }
    out
}

/// The text of a page without tags, entities that matter here, or Markdown
/// emphasis and code marks.
fn strip_markup(page: &str) -> String {
    let mut out = String::with_capacity(page.len());
    let mut in_tag = false;
    for ch in page.chars() {
        match ch {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' if in_tag => in_tag = false,
            _ if in_tag => {}
            '*' | '`' | '|' => out.push(' '),
            _ => out.push(ch),
        }
    }
    out.replace("&nbsp;", " ").replace("&amp;", "&")
}

/// Sentences: a line ends one, and so does a `.` followed by a space.
fn sentences(text: &str) -> impl Iterator<Item = &str> {
    text.lines().flat_map(|line| {
        let mut rest = line;
        std::iter::from_fn(move || {
            if rest.trim().is_empty() {
                return None;
            }
            let end = rest
                .char_indices()
                .find(|&(at, ch)| {
                    ch == '.' && rest[at + 1..].starts_with(|c: char| c.is_whitespace())
                })
                .map_or(rest.len(), |(at, _)| at + 1);
            let (sentence, tail) = rest.split_at(end);
            rest = tail;
            Some(sentence)
        })
    })
}

/// `H:MM` / `HH:MM` times in `sentence` as `(minutes after midnight, end offset)`.
fn times(sentence: &str) -> Vec<(u16, usize)> {
    let bytes = sentence.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b':' {
            let hour_start = (0..at)
                .rev()
                .take_while(|&i| bytes[i].is_ascii_digit())
                .last()
                .unwrap_or(at);
            let minute_end = (at + 1..bytes.len())
                .take_while(|&i| bytes[i].is_ascii_digit())
                .last()
                .map_or(at + 1, |i| i + 1);
            let hour = sentence[hour_start..at].parse::<u16>().ok();
            let minute = sentence[at + 1..minute_end].parse::<u16>().ok();
            if let (Some(hour), Some(minute)) = (hour, minute)
                && (1..=2).contains(&(at - hour_start))
                && minute_end - (at + 1) == 2
                && hour <= 24
                && minute < 60
            {
                out.push((hour % 24 * 60 + minute, minute_end));
                at = minute_end;
                continue;
            }
        }
        at += 1;
    }
    out
}

/// `UTC+8`, `UTC-5`, `UTC+05:30`, `UTC+08:00` as minutes east of UTC.
fn zone(sentence: &str) -> Option<i16> {
    let rest = &sentence[sentence.find("UTC")? + 3..];
    let sign = match rest.chars().next()? {
        '+' => 1,
        '-' | '\u{2212}' => -1,
        _ => return None,
    };
    let body: String = rest[1..]
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == ':')
        .collect();
    let (hours, minutes) = body.split_once(':').unwrap_or((body.as_str(), "0"));
    let hours: i16 = hours.parse().ok()?;
    let minutes: i16 = minutes.parse().ok()?;
    ((0..=14).contains(&hours) && minutes < 60).then_some(sign * (hours * 60 + minutes))
}

/// The words of a clause, without the punctuation around them.
fn words(clause: &str) -> impl Iterator<Item = &str> {
    clause
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '(' | ')' | '[' | ']' | '"'))
        .map(|word| word.trim_end_matches('.'))
        .filter(|word| !word.is_empty())
}

/// `qwen3.8-max`, `deepseek-v4.1-flash-1017`, `auto`: an id-shaped word that
/// carries a digit (or is the platform's `auto`).
fn looks_like_model_id(word: &str) -> bool {
    let shaped = (2..=64).contains(&word.len())
        && !word.starts_with("UTC")
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
        && word.starts_with(|c: char| c.is_ascii_alphabetic());
    shaped && (word.bytes().any(|b| b.is_ascii_digit()) || word == "auto")
}
