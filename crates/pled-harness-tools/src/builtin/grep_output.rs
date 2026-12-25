//! `grep` output shaping: row clipping, footers and the `files` / `count` summaries.

use std::borrow::Cow;

use grep_regex::RegexMatcher;
use serde::Deserialize;

use super::lane::LANE_LINE_LIMIT;

/// Longest line (bytes) a hit or context row carries. A minified bundle or a
/// lockfile can put 100 KB on one line; one such hit would eat the whole
/// output cap and push every other hit out of the head+tail cut. Past this the
/// row keeps a window starting just before the first match and names the full
/// length, so the model still sees where and what matched and can `read` it.
pub(super) const MAX_LINE_BYTES: usize = 240;

/// What a search produced: output rows, hit count, and the files it could not
/// search to the end because a line is longer than the lane's buffer cap.
pub(super) struct Found {
    pub(super) rows: Vec<String>,
    pub(super) hits: usize,
    /// Matching files in walk order with their hit counts (`files` / `count` modes).
    pub(super) files: Vec<(String, usize)>,
    pub(super) too_long: Vec<String>,
    /// Credential and secret files a tree search left out.
    pub(super) secrets_skipped: usize,
}

/// How `grep` reports what it found.
#[derive(Deserialize, Default, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Mode {
    /// `path:N:text` rows.
    #[default]
    Content,
    /// Unique matching paths, one per line.
    Files,
    /// `path: N` per matching file.
    Count,
}

/// The `files` / `count` body: one row per matching file, at most `max` of them,
/// and the number of files in the footer when more matched.
pub(super) fn summary_body(mode: Mode, files: &[(String, usize)], max: usize) -> String {
    let mut body = files
        .iter()
        .take(max)
        .map(|(path, hits)| match mode {
            Mode::Count => format!("{path}: {hits}"),
            Mode::Content | Mode::Files => path.clone(),
        })
        .collect::<Vec<_>>()
        .join("\n");
    match mode {
        Mode::Files if files.len() >= max => body.push_str(&format!(
            "\n— stopped at max_results={max} files; more may exist, narrow `path`/`glob` or \
             raise `max_results`"
        )),
        Mode::Count if files.len() > max => body.push_str(&format!(
            "\n— {} more files not listed (max_results={max}); narrow `path`/`glob` or raise \
             `max_results`",
            files.len() - max
        )),
        Mode::Content | Mode::Files | Mode::Count => {}
    }
    body
}

/// Paths named in the too-long footer; the rest are counted.
const MAX_TOO_LONG_NAMED: usize = 5;

/// Footer naming the files not searched to the end (never silent), bounded.
pub(super) fn too_long_note(paths: &[String]) -> String {
    let limit_mib = LANE_LINE_LIMIT / (1024 * 1024);
    let named = paths
        .iter()
        .take(MAX_TOO_LONG_NAMED)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    let more = paths.len().saturating_sub(MAX_TOO_LONG_NAMED);
    let more = if more > 0 {
        format!(" and {more} more")
    } else {
        String::new()
    };
    format!(
        "\n— not searched past a line longer than {limit_mib} MiB: {named}{more}; search those \
         with `bash` (e.g. `grep -c`)"
    )
}

/// `line` unchanged when short; otherwise a `MAX_LINE_BYTES` window starting
/// a quarter-window before the first match (a context row has none and keeps
/// its start), `…` on each cut side, and the line's full length.
pub(super) fn clip_line<'a>(line: &'a str, matcher: &RegexMatcher) -> Cow<'a, str> {
    use grep_matcher::Matcher as _;

    if line.len() <= MAX_LINE_BYTES {
        return Cow::Borrowed(line);
    }
    let hit_start = matcher
        .find(line.as_bytes())
        .ok()
        .flatten()
        .map_or(0, |m| m.start());
    let begin = floor_char_boundary(line, hit_start.saturating_sub(MAX_LINE_BYTES / 4));
    let end = floor_char_boundary(line, begin + MAX_LINE_BYTES);
    let lead = if begin > 0 { "…" } else { "" };
    let trail = if end < line.len() { "…" } else { "" };
    Cow::Owned(format!(
        "{lead}{}{trail} [line is {} bytes]",
        &line[begin..end],
        line.len()
    ))
}

/// Largest char boundary `<= index` (`line.len()` past the end). Same as
/// `str::floor_char_boundary`, which is newer than the workspace MSRV (1.90).
pub(super) fn floor_char_boundary(line: &str, index: usize) -> usize {
    if index >= line.len() {
        return line.len();
    }
    let mut index = index;
    while !line.is_char_boundary(index) {
        index -= 1;
    }
    index
}
