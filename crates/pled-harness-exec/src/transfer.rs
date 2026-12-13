//! Progress lines of the common transfer tools, as a percent. Only when the tool
//! prints them: most of these are silent without a TTY (`scp`, `docker pull`),
//! and then the task's measured throughput is all there is (`activity`).
//!
//! - rsync `--info=progress2` and the per-file line: `  1.2G  45%  12.3MB/s  0:01:23 (xfr#3, to-chk=10/50)`
//! - curl's meter: twelve columns, the received (or transferred) share in the
//!   third (fifth) one
//! - wget: the bar (`45%[=====>   ] 12.3M  1.2MB/s  eta 3s`) and the dot style
//! - pv: `1.2GiB 0:00:10 [ 120MiB/s] [=====>   ] 45% ETA 0:00:12`
//!
//! Each parser is guarded by a literal it cannot match without.

use std::sync::OnceLock;

use regex::Regex;

static RSYNC_RE: OnceLock<Regex> = OnceLock::new();
static WGET_BAR_RE: OnceLock<Regex> = OnceLock::new();
static WGET_DOTS_RE: OnceLock<Regex> = OnceLock::new();
static PV_RE: OnceLock<Regex> = OnceLock::new();

fn regex(lock: &'static OnceLock<Regex>, pattern: &'static str) -> &'static Regex {
    lock.get_or_init(|| match Regex::new(pattern) {
        Ok(re) => re,
        Err(err) => panic!("static regex compilation failed for '{pattern}': {err}"),
    })
}

fn percent_of(re: &Regex, line: &str) -> Option<f32> {
    let pct: f32 = re.captures(line)?.get(1)?.as_str().parse().ok()?;
    (pct <= 100.0).then_some(pct)
}

/// The percent a transfer tool's progress line states, if the line is one.
pub(crate) fn parse_transfer_percent(line: &str) -> Option<f32> {
    if line.contains("B/s")
        && let Some(pct) = percent_of(
            regex(
                &RSYNC_RE,
                r"^\s*[\d.,]+[kKMGT]?\s+(\d{1,3})%\s+[\d.,]+\s*[kKMGT]?B/s\s+(?:\d+:)?\d+:\d{2}\b",
            ),
            line,
        )
    {
        return Some(pct);
    }
    if line.contains('%') {
        if let Some(pct) = percent_of(regex(&WGET_BAR_RE, r"^\s*(\d{1,3})%\[[=>. ]*\]"), line) {
            return Some(pct);
        }
        if let Some(pct) = percent_of(
            regex(
                &WGET_DOTS_RE,
                r"^\s*\d+[KMGT]?\s+[. ]{10,}\s+(\d{1,3})%\s+[\d.,]+[KMGT]?\s",
            ),
            line,
        ) {
            return Some(pct);
        }
        if line.contains("] ")
            && let Some(pct) =
                percent_of(regex(&PV_RE, r"\]\s+(\d{1,3})%(?:\s+ETA\b.*)?\s*$"), line)
        {
            return Some(pct);
        }
    }
    parse_curl_meter(line)
}

/// One data row of curl's progress meter:
/// `% Total, Total, % Received, Received, % Xferd, Xferd, Avg Dload, Avg Upload,
/// Time Total, Time Spent, Time Left, Speed`.
fn parse_curl_meter(line: &str) -> Option<f32> {
    if !line.starts_with(|c: char| c.is_ascii_digit() || c == ' ') || !line.contains(':') {
        return None;
    }
    if line.split_whitespace().count() != 12 {
        return None;
    }
    let cols: Vec<&str> = line.split_whitespace().collect();
    if !cols[8..11].iter().all(|time| time.contains(':')) {
        return None;
    }
    let share = |col: &str| col.parse::<u8>().ok().filter(|pct| *pct <= 100);
    let received = share(cols[2])?;
    let transferred = share(cols[4])?;
    share(cols[0])?;
    Some(f32::from(received.max(transferred)))
}

#[cfg(test)]
#[path = "transfer_tests.rs"]
mod transfer_tests;
