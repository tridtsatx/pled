//! Smart `read`: big files come back as an outline (`pled_harness_outline`: signatures and
//! the start of every body kept, the rest behind `… N lines hidden (La-Lb) …` markers),
//! and hidden code is shown on request by symbol (`symbol:"Foo::bar"`) or by line
//! range (`expand:["44-80"]`). `read.rs` calls [`smart_read`] before its plain path.
//!
//! Only the lines actually shown carry anchors and are reported to the file ledger as
//! seen, so editing hidden code needs a `symbol`/`expand` read first.
//! No state: each call parses afresh (bounded by `pled_harness_outline`'s caps) on the
//! blocking pool.

use std::borrow::Cow;
use std::fmt::Write as _;
use std::ops::Range;
use std::path::Path;

use async_trait::async_trait;
use pled_harness_outline::{
    Hidden, Lang, Outline, OutlineOpts, Segment, find_symbol, symbol_paths,
};
use pled_harness_types::ReadConfig;
use serde::Deserialize;
use serde_json::Value;

use super::read::{Listing, ReadTool};
use crate::{Tool, ToolCtx, ToolError, ToolKind, ToolOutput};

/// Auto mode shows an outline only when it is below this share of the plain read.
const WORTH_PERCENT: usize = 60;
/// Symbol matches rendered in full; the rest are listed by name.
const MAX_SYMBOL_HITS: usize = 10;
/// Symbol names suggested when a lookup finds nothing.
const MAX_SUGGESTIONS: usize = 40;
/// Marker indentation is copied from the first hidden line, up to this many bytes.
const MAX_MARKER_INDENT: usize = 32;

/// The `mode` parameter of `read`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReadMode {
    /// Outline when the file is over `[read].outline_threshold` lines, its language is
    /// supported and the outline is clearly shorter; the plain file otherwise.
    #[default]
    Auto,
    /// Always the plain file.
    Full,
    /// Always an outline (an error when the file cannot be outlined).
    Outline,
}

/// The smart-read part of a `read` call.
pub(crate) struct SmartArgs<'a> {
    pub mode: ReadMode,
    pub symbol: Option<&'a str>,
    pub expand: &'a [String],
    /// `offset` or `limit` was given: always a plain ranged read.
    pub ranged: bool,
    pub anchors: bool,
}

/// Select source ranges independently of the caller's numbering preference.
/// The common `read` path captures the version once after rendering.
pub(super) async fn smart_read(
    args: &SmartArgs<'_>,
    text: &str,
    full_path: &Path,
    shown_path: &str,
    settings: &ReadConfig,
) -> Result<Option<(Listing, String)>, ToolError> {
    if args.ranged {
        return Ok(None);
    }
    if args.symbol.is_some() || !args.expand.is_empty() {
        let lines: Vec<_> = text.lines().collect();
        return targeted_read(args, text, &lines, full_path, shown_path)
            .await
            .map(Some);
    }
    let outline = match args.mode {
        ReadMode::Full => return Ok(None),
        ReadMode::Auto => {
            let threshold = settings.outline_threshold;
            if threshold == 0 || text.lines().nth(threshold).is_none() {
                return Ok(None);
            }
            let Ok(outline) = outline_of(text, full_path).await else {
                return Ok(None);
            };
            outline
        }
        ReadMode::Outline => outline_of(text, full_path)
            .await
            .map_err(|e| ToolError::failed(format!("{e}; use mode:\"full\" or offset/limit")))?,
    };
    let lines: Vec<_> = text.lines().collect();
    let header = format!(
        "outline of {shown_path} ({} lines, {} shown); use symbol:\"name\" or \
         expand:[\"a-b\"] to see hidden code; mode:\"full\" for everything",
        outline.total_lines,
        outline.shown_lines()
    );
    let segments = outline.segments();
    if args.mode == ReadMode::Auto {
        // Use the same anchored-size estimate for both output formats.
        let shown = segments
            .iter()
            .map(|segment| match segment {
                Segment::Shown(range) => (range.start..range.end)
                    .map(|i| row_len(i, lines[i]))
                    .sum::<usize>(),
                Segment::Hidden(hidden) => marker(hidden, &lines).len() + 1,
            })
            .sum::<usize>();
        if (header.len() + shown) * 100 >= plain_len(&lines) * WORTH_PERCENT {
            return Ok(None);
        }
    }
    let mut out = Listing::new(args.anchors);
    out.text = header;
    for segment in segments {
        match segment {
            Segment::Shown(range) => {
                for i in range.clone() {
                    out.push(i, lines[i])?;
                }
            }
            Segment::Hidden(hidden) => {
                out.text.push('\n');
                out.text.push_str(&marker(hidden, &lines));
            }
        }
    }
    let preview = format!(
        "outline: {} of {} lines",
        outline.shown_lines(),
        outline.total_lines
    );
    Ok(Some((out, preview)))
}

/// Outline `text` on the blocking pool (parsing is CPU-bound, up to the parse timeout).
async fn outline_of(text: &str, path: &Path) -> Result<Outline, String> {
    let lang = Lang::from_path(path).ok_or_else(|| "no outline for this file type".to_string())?;
    let opts = OutlineOpts::default();
    if text.len() > opts.max_input_bytes {
        return Err(format!(
            "file too large for an outline ({} bytes, cap {})",
            text.len(),
            opts.max_input_bytes
        ));
    }
    let owned = text.to_string();
    tokio::task::spawn_blocking(move || pled_harness_outline::outline(&owned, lang, &opts))
        .await
        .map_err(|e| format!("outline task failed: {e}"))?
        .map_err(|e| e.to_string())
}

/// `symbol` and/or `expand`: the requested blocks in request order.
async fn targeted_read(
    args: &SmartArgs<'_>,
    text: &str,
    lines: &[&str],
    full_path: &Path,
    shown_path: &str,
) -> Result<(Listing, String), ToolError> {
    let mut blocks: Vec<(Cow<'_, str>, Range<usize>)> = Vec::new();
    let mut extra = String::new();
    if let Some(query) = args.symbol {
        let outline = outline_of(text, full_path).await.map_err(|e| {
            ToolError::failed(format!(
                "cannot look up symbols: {e}; use expand:[\"a-b\"] or offset/limit"
            ))
        })?;
        let hits = find_symbol(&outline, query);
        if hits.is_empty() {
            return Err(ToolError::failed(no_symbol_message(
                query, shown_path, &outline,
            )));
        }
        for hit in hits.iter().take(MAX_SYMBOL_HITS) {
            let header = format!("{} {} in {shown_path}", hit.kind, hit.path);
            blocks.push((Cow::Owned(header), hit.lines.clone()));
        }
        if hits.len() > MAX_SYMBOL_HITS {
            let rest: Vec<String> = hits
                .iter()
                .skip(MAX_SYMBOL_HITS)
                .map(|h| format!("{} (L{}-L{})", h.path, h.lines.start + 1, h.lines.end))
                .collect();
            let _ = write!(
                extra,
                "\n\n{} more matches: {}",
                rest.len(),
                rest.join(", ")
            );
        }
    }
    for spec in args.expand {
        let range = parse_range(spec, lines.len())?;
        blocks.push((Cow::Borrowed(shown_path), range));
    }
    let mut out = Listing::new(args.anchors);
    for (k, (header, range)) in blocks.iter().enumerate() {
        if k > 0 {
            out.text.push_str("\n\n");
        }
        let _ = writeln!(out.text, "{header} (L{}-L{}):", range.start + 1, range.end);
        for i in range.clone() {
            out.push(i, lines[i])?;
        }
    }
    out.text.push_str(&extra);
    let preview = match (args.symbol, blocks.len()) {
        (Some(q), _) => format!("symbol {q}"),
        (None, 1) => "1 range".to_string(),
        (None, n) => format!("{n} ranges"),
    };
    Ok((out, preview))
}

fn no_symbol_message(query: &str, shown_path: &str, outline: &Outline) -> String {
    let paths = symbol_paths(outline);
    if paths.is_empty() {
        return format!("no symbol \"{query}\" in {shown_path} (no declarations found)");
    }
    let listed: Vec<&str> = paths
        .iter()
        .take(MAX_SUGGESTIONS)
        .map(String::as_str)
        .collect();
    let more = paths.len().saturating_sub(MAX_SUGGESTIONS);
    let tail = if more > 0 {
        format!(" (+{more} more)")
    } else {
        String::new()
    };
    format!(
        "no symbol \"{query}\" in {shown_path}; symbols: {}{tail}",
        listed.join(", ")
    )
}

/// `"44-80"`, `"L44-L80"` or `"44"` (1-based, inclusive) → 0-based rows. The end is
/// clamped to the file; a start past the end is an error.
pub(crate) fn parse_range(spec: &str, total: usize) -> Result<Range<usize>, ToolError> {
    let bad = || {
        ToolError::invalid(format!(
            "expand: bad range \"{spec}\" (use \"a-b\", 1-based)"
        ))
    };
    let number = |s: &str| -> Result<usize, ToolError> {
        let s = s.trim();
        let s = s.strip_prefix(['L', 'l']).unwrap_or(s);
        s.parse::<usize>().map_err(|_| bad())
    };
    let (a, b) = match spec.split_once('-') {
        Some((a, b)) => (number(a)?, number(b)?),
        None => {
            let a = number(spec)?;
            (a, a)
        }
    };
    if a == 0 || b < a {
        return Err(bad());
    }
    if a > total {
        return Err(ToolError::invalid(format!(
            "expand: range \"{spec}\" starts past the end of the file ({total} lines)"
        )));
    }
    Ok(a - 1..b.min(total))
}

/// `    … 37 lines hidden (L44-L80): fn foo …`, indented like the hidden code. Never
/// looks like an anchor, so it cannot be mistaken for an editable line.
pub(crate) fn marker(hidden: &Hidden, lines: &[&str]) -> String {
    let range = &hidden.lines;
    let indent: String = range
        .clone()
        .filter_map(|i| lines.get(i))
        .find(|l| !l.trim().is_empty())
        .map(|l| {
            l.chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .take(MAX_MARKER_INDENT)
                .collect()
        })
        .unwrap_or_default();
    let label = hidden
        .label
        .as_deref()
        .map(|l| format!(": {l}"))
        .unwrap_or_default();
    format!(
        "{indent}… {} lines hidden (L{}-L{}){label} …",
        range.len(),
        range.start + 1,
        range.end
    )
}

fn row_len(index: usize, line: &str) -> usize {
    (index + 1).ilog10() as usize + 1 + 5 + line.len() + 1
}

/// Length of the plain anchored read (`N#hh| text` per line), for the auto-mode check.
fn plain_len(lines: &[&str]) -> usize {
    lines
        .iter()
        .enumerate()
        .map(|(i, line)| row_len(i, line))
        .sum()
}

/// `read` with the `[read]` settings of the config; the daemon registers it over the
/// default [`ReadTool`] (same name, description and schema).
pub struct ConfiguredRead {
    settings: ReadConfig,
}

impl ConfiguredRead {
    pub fn new(settings: ReadConfig) -> Self {
        Self { settings }
    }
}

static READ: ReadTool = ReadTool;

#[async_trait]
impl Tool for ConfiguredRead {
    fn name(&self) -> &str {
        READ.name()
    }

    fn description(&self) -> &str {
        READ.description()
    }

    fn schema(&self) -> Value {
        READ.schema()
    }

    fn kind(&self) -> ToolKind {
        READ.kind()
    }

    async fn call(&self, input: Value, ctx: &ToolCtx) -> Result<ToolOutput, ToolError> {
        READ.call_with(input, ctx, &self.settings).await
    }
}

#[cfg(test)]
#[path = "read_outline_tests.rs"]
mod read_outline_tests;
