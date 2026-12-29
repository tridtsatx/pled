//! `read`: file contents with hashline anchors (`12#ab| code`) for the `edit` tool.

use std::fmt::Write as _;
use std::path::Path;

#[path = "read_file.rs"]
mod file;

use file::{Loaded, MAX_LINE_BYTES, MAX_WINDOW_BYTES, MAX_WINDOW_LINES, load_file, long_line};

use async_trait::async_trait;
use pled_harness_doc_types::pdf::WorkerMode;
use pled_harness_types::ReadConfig;
use serde::Deserialize;
use serde_json::{Value, json};

use super::helpers::{ask_secret_read_unless_attached, parse_input, preview_body, upload_gone};
use super::read_outline::{ReadMode, SmartArgs, smart_read};
use crate::hashline::{MAX_DISPLAY_CHARS, annotated_line};
use crate::read_delivery::{ReadSource, Rows};
use crate::{Tool, ToolCtx, ToolError, ToolKind, ToolOutput};

pub const NAME: &str = "read";

pub(super) const DEFAULT_LINE_LIMIT: usize = 400;

/// Text files above this size are never loaded whole: only a window of lines is
/// streamed from disk (the first [`DEFAULT_LINE_LIMIT`] without `offset`/`limit`, else
/// the requested range). Images have their own input cap.
pub(crate) const MAX_READ_BYTES: u64 = 8 * 1024 * 1024;

/// How many of the first bytes decide "this is binary".
const BINARY_SNIFF_BYTES: usize = 8192;

/// A unit struct (also constructible with `default()`): `read_outline::ConfiguredRead`
/// keeps a `static` of it, so it carries no `DefinitionCache`; the registry's own
/// definitions cache covers the per-step cost.
#[derive(Default)]
pub struct ReadTool;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum InputMode {
    #[default]
    Auto,
    Full,
    Outline,
    Markdown,
    Images,
    Render,
}

impl InputMode {
    fn to_text_mode(self) -> Result<ReadMode, ToolError> {
        match self {
            Self::Auto => Ok(ReadMode::Auto),
            Self::Full => Ok(ReadMode::Full),
            Self::Outline => Ok(ReadMode::Outline),
            Self::Markdown | Self::Images | Self::Render => Err(ToolError::invalid(
                "modes `markdown`, `images` and `render` are only valid for PDF files",
            )),
        }
    }

    fn to_pdf_mode(self) -> Result<WorkerMode, ToolError> {
        match self {
            Self::Auto | Self::Markdown => Ok(WorkerMode::Markdown),
            Self::Images => Ok(WorkerMode::Images),
            Self::Render => Ok(WorkerMode::Render),
            Self::Full | Self::Outline => Err(ToolError::invalid(
                "modes `full` and `outline` are for text files; for PDFs use `markdown`, \
                 `images`, or `render`",
            )),
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(super) struct ReadInput {
    pub(super) path: String,
    pub(super) offset: Option<usize>,
    pub(super) limit: Option<usize>,
    /// `false` opts out of anchors and gives plain `{number}\t{line}` numbering.
    pub(super) anchors: Option<bool>,
    /// Text: `auto` (default) / `full` / `outline`. PDF: `markdown` (default) / `images` / `render`.
    pub(super) mode: Option<InputMode>,
    /// Show this declaration in full (`bar`, `Foo::bar`).
    pub(super) symbol: Option<String>,
    /// Show these 1-based line ranges in full (`"44-80"`).
    pub(super) expand: Vec<String>,
    /// PDF only: 1-based page selection such as `"1-5,8"`.
    pub(super) pages: Option<String>,
    /// PDF `mode:"images"` only: placeholder ids such as `["p3#2"]`.
    pub(super) images: Vec<String>,
}

impl ReadInput {
    fn parse(mut input: Value) -> Result<Self, ToolError> {
        // Some callers fill every optional selector, even for an ordinary line read.
        for key in ["expand", "images"] {
            if let Some(value) = input.get_mut(key)
                && matches!(value, Value::Null | Value::Bool(false))
            {
                *value = Value::Array(Vec::new());
            }
        }
        let mut args = parse_input::<Self>(input)?;
        args.symbol = args.symbol.filter(|s| !s.trim().is_empty());
        args.pages = args.pages.filter(|s| !s.trim().is_empty());
        args.images.retain(|s| !s.trim().is_empty());
        args.offset = args.offset.filter(|&n| n != 0);
        args.limit = args.limit.filter(|&n| n != 0);
        if (args.offset.is_some() || args.limit.is_some())
            && (args.symbol.is_some() || !args.expand.is_empty())
        {
            return Err(ToolError::invalid(
                "Line and outline selectors cannot be combined. Retry with `path` and \
                 `offset`/`limit` only, or with `path` and `symbol`/`expand` only.",
            ));
        }
        Ok(args)
    }
}

#[async_trait]
impl Tool for ReadTool {
    fn name(&self) -> &str {
        NAME
    }

    fn description(&self) -> &str {
        include_str!("../prompts/read.md").trim()
    }

    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "required": ["path"],
            "properties": {
                "path": {"type": "string", "description": "File path, absolute or relative to the working directory."},
                "offset": {"type": "integer", "minimum": 1, "description": "Line read: start here (1-based). Omit for symbol/expand."},
                "limit": {"type": "integer", "minimum": 1, "description": "Line read: at most this many lines (default 400; explicit limit accepted up to 2000). Omit for symbol/expand."},
                "anchors": {"type": "boolean", "description": "Edit anchors on each line; default: on when you can `edit`, off in Plan mode. false = plain line numbers."},
                "mode": {"type": "string", "enum": ["auto", "full", "outline", "markdown", "images", "render"], "default": "auto", "description": "Text: auto (outline big source), full, outline. PDF: markdown (default), images (extract by id), render (page bitmaps)."},
                "symbol": {"type": "string", "description": "Outline read: show a declaration in full, e.g. Foo::bar. Omit offset/limit."},
                "expand": {"type": "array", "items": {"type": "string"}, "description": "Outline read: show marked ranges, e.g. [\"44-80\"]. Omit offset/limit."},
                "pages": {"type": "string", "description": "PDF only: 1-based page selection, e.g. \"1-5,8\". Default: from page 1, capped."},
                "images": {"type": "array", "items": {"type": "string"}, "description": "PDF mode=\"images\" only: placeholder ids to extract, e.g. [\"p3#2\"]."}
            }
        })
    }

    fn kind(&self) -> ToolKind {
        ToolKind::ReadOnly
    }

    /// `call_with` the default `[read]` settings (the daemon registers
    /// `read_outline::ConfiguredRead` with the configured ones).
    async fn call(&self, input: Value, ctx: &ToolCtx) -> Result<ToolOutput, ToolError> {
        self.call_with(input, ctx, &ReadConfig::default()).await
    }
}

impl ReadTool {
    /// Asks before pulling a secret file into the context, refuses anything but a
    /// regular file (a fifo would block on open), reads on the blocking pool, rejects
    /// files with a NUL byte in the first 8 KiB, answers outline / `symbol` / `expand`
    /// reads via `read_outline::smart_read`, else applies offset/limit, formats
    /// `LINE#HASH| line` (or `{:>6}\t{line}` with `anchors:false`), appends a
    /// `— N more lines; read with offset=` footer when the listing stopped short, title `Read <path>`,
    /// preview = the listing (bounded) so the transcript cell can show and expand it.
    pub(crate) async fn call_with(
        &self,
        input: Value,
        ctx: &ToolCtx,
        settings: &ReadConfig,
    ) -> Result<ToolOutput, ToolError> {
        let args = ReadInput::parse(input)?;
        if args.path.is_empty() {
            return Err(ToolError::invalid("path cannot be empty"));
        }
        if crate::docs::is_docs_url(&args.path) {
            return read_doc(&args, ctx);
        }
        let full_path = ctx.resolve(Path::new(&args.path));
        // Reading a credential or secret file pulls it into the model's
        // context. `read` is ToolKind::ReadOnly (allowed in every mode without
        // a prompt), so route a secret read through the same predicate the
        // shell gate uses and ask with Exec/Confirm semantics (Build and Auto
        // ask, Plan denies). grep/glob/ls/symbols skip hidden files, so they do
        // not surface `.env`/`.ssh`; `read` with an explicit path is the one
        // tool that otherwise reads a secret unprompted. Asked before the ledger
        // lock below, so a pending prompt never holds up writers of the path.
        if let Some(gone) = upload_gone(ctx, &full_path, &args.path).await {
            return Err(gone);
        }
        // A path the user attached is theirs to have read: no prompt, even for a secret.
        ask_secret_read_unless_attached(ctx, &args.path, &full_path).await?;
        let lock = ctx.host.ledger_lock(std::slice::from_ref(&full_path)).await;
        if super::read_office::is_office_path(&full_path) {
            // No ledger entry, and a conversion can take 30 s: writers of the path must not wait for it.
            drop(lock);
            return super::read_office::read_office(&full_path, &args.path, &args, ctx).await;
        }
        let (args, full_path, loaded) = tokio::task::spawn_blocking(move || {
            if !std::fs::metadata(&full_path)?.is_file() {
                return Err(ToolError::failed(format!(
                    "cannot read {}: not a regular file",
                    args.path
                )));
            }
            let loaded = load_file(&mut std::fs::File::open(&full_path)?, &args)?;
            Ok((args, full_path, loaded))
        })
        .await
        .map_err(|e| ToolError::failed(format!("read task failed: {e}")))??;

        if matches!(loaded, Loaded::Pdf) {
            // The header check is done; a PDF read creates no ledger entry.
            drop(lock);
            if args.offset.is_some() || args.limit.is_some() {
                return Err(ToolError::invalid(
                    "`offset`/`limit` are for text files; for PDFs use `pages` (e.g. \"1-5,8\")",
                ));
            }
            if args.symbol.is_some() || !args.expand.is_empty() {
                return Err(ToolError::invalid(
                    "`symbol`/`expand` are not supported for PDFs; use `pages`, `mode`, and `images`",
                ));
            }
            let pdf_mode = args.mode.unwrap_or_default().to_pdf_mode()?;
            if pdf_mode != WorkerMode::Images && !args.images.is_empty() {
                return Err(ToolError::invalid(
                    "`images` is only valid with mode=\"images\"",
                ));
            }
            if pdf_mode == WorkerMode::Images && args.pages.is_some() {
                return Err(ToolError::invalid(
                    "`pages` is not used with mode=\"images\"; pass placeholder ids like [\"p3#2\"] in `images`",
                ));
            }
            return super::read_pdf::pdf_output(
                full_path,
                &args.path,
                pdf_mode,
                args.pages,
                args.images,
                ctx,
            )
            .await;
        }

        if args.pages.is_some() || !args.images.is_empty() {
            return Err(ToolError::invalid(
                "`pages` and `images` are only valid for PDF files",
            ));
        }
        let text_mode = args.mode.unwrap_or_default().to_text_mode()?;
        let offset = args.offset.unwrap_or(1);
        let anchors = args.anchors.unwrap_or_else(|| ctx.edits_by_anchor());
        let request = SmartArgs {
            mode: text_mode,
            symbol: args.symbol.as_deref(),
            expand: &args.expand,
            ranged: args.offset.is_some() || args.limit.is_some(),
            anchors,
        };
        let (listing, preview, version, _borrow) = match loaded {
            Loaded::Pdf => {
                // Handled by the early return above.
                return Err(ToolError::failed("unreachable pdf state"));
            }
            Loaded::Image(bytes) => {
                return Ok(super::read_image::image_output(bytes, &args.path).await);
            }
            Loaded::Text(text) => {
                let borrow = ctx
                    .host
                    .ledger_acquire_borrow(
                        &ctx.agent,
                        &full_path,
                        crate::host::BorrowMode::Shared,
                        None,
                        args.symbol.as_deref(),
                        Some(text.as_str()),
                        None,
                    )
                    .await?;
                let delta = if request.mode == ReadMode::Auto
                    && !request.ranged
                    && args.symbol.is_none()
                    && args.expand.is_empty()
                {
                    ctx.host
                        .ledger_delta_read(&ctx.agent, &full_path, &text, anchors)
                        .await
                } else {
                    None
                };
                let (listing, preview) = if let Some(delta) = delta {
                    let lines: Vec<&str> = text.lines().collect();
                    let mut listing = Listing::new(anchors);
                    let shift = if delta.total_lines != delta.old_line_count {
                        let diff = delta.total_lines as isize - delta.old_line_count as isize;
                        format!(
                            "; lines {} -> {} ({diff:+})",
                            delta.old_line_count, delta.total_lines
                        )
                    } else {
                        String::new()
                    };
                    listing.text = format!(
                        "[delta: {} — {} line(s) changed since @{} -> @{}{shift}; pass mode:\"full\" for whole file]",
                        args.path, delta.changed_lines, delta.old_short, delta.new_short
                    );
                    for (idx, span) in delta.ranges.iter().enumerate() {
                        if idx > 0 {
                            listing.text.push_str("\n…");
                        }
                        for line_idx in span.clone() {
                            if let Some(line) = lines.get(line_idx) {
                                listing.push(line_idx, line)?;
                            }
                        }
                    }
                    let preview = format!(
                        "delta: {} line(s) changed (~{} tokens saved)",
                        delta.changed_lines, delta.saved_tokens
                    );
                    (listing, preview)
                } else {
                    match smart_read(&request, &text, &full_path, &args.path, settings).await? {
                        Some(rendered) => rendered,
                        None => {
                            let mut listing = Listing::new(anchors);
                            let limit = args.limit.unwrap_or(DEFAULT_LINE_LIMIT);
                            for line in text.lines().skip(offset - 1).take(limit) {
                                if !listing.fits(line) && listing.count > 0 {
                                    break;
                                }
                                listing.push(offset - 1 + listing.count, line)?;
                            }
                            if let Some(note) =
                                continuation(text.lines().count(), offset, listing.count)
                            {
                                let _ = write!(listing.text, "\n— {note}");
                            }
                            let preview = preview_body(&listing.text);
                            (listing, preview)
                        }
                    }
                };
                let version = ctx
                    .host
                    .ledger_snapshot(&ctx.agent, &full_path, ReadSource::File(&text))
                    .await;
                (listing, preview, version, borrow)
            }
            Loaded::Window { lines, capped } => {
                let borrow = ctx
                    .host
                    .ledger_acquire_borrow(
                        &ctx.agent,
                        &full_path,
                        crate::host::BorrowMode::Shared,
                        None,
                        None,
                        None,
                        None,
                    )
                    .await?;
                let mut listing = Listing::new(anchors);
                let refs: Vec<_> = lines.iter().map(String::as_str).collect();
                for (i, line) in refs.iter().enumerate() {
                    listing.push(offset - 1 + i, line)?;
                }
                if capped || !request.ranged {
                    let next = offset.saturating_add(lines.len());
                    let _ = write!(
                        listing.text,
                        "\n— file is larger than the {MAX_READ_BYTES} byte read cap, so it was not read whole; read on with offset={next}, limit={DEFAULT_LINE_LIMIT}, or search it with `grep` instead"
                    );
                }
                let version = ctx
                    .host
                    .ledger_snapshot(
                        &ctx.agent,
                        &full_path,
                        ReadSource::Window {
                            first: offset - 1,
                            lines: &refs,
                        },
                    )
                    .await;
                let preview = preview_body(&listing.text);
                (listing, preview, version, borrow)
            }
        };
        let mut out = ToolOutput::text(listing.text)
            .with_title(format!("Read {}", args.path))
            .with_preview(preview);
        if let Some(version) = version {
            out.reads.add(version, listing.rows);
        }
        Ok(out)
    }
}

/// When a listing stopped short, a footer names the remainder and the `offset`
/// that continues it, so the model can page on its own. The char cap needs no
/// hint — the turn loop's cap reports its own cut.
pub(super) fn continuation(total_lines: usize, offset: usize, shown: usize) -> Option<String> {
    let next_offset = offset.saturating_add(shown);
    let remaining = total_lines.saturating_sub(next_offset.saturating_sub(1));
    (remaining > 0).then(|| {
        let noun = if remaining == 1 { "line" } else { "lines" };
        format!(
            "{remaining} more {noun} ({total_lines} total; pass limit up to 2000 for more); read with offset={next_offset}"
        )
    })
}

/// A `pled://docs` built-in doc: no file, so no secret-read prompt, no ledger
/// record and no outline; plain numbering, since anchors would invite an `edit`.
/// `pled://docs/tools/<name>` is the doc of one of the caller's tools (`super::lazy`).
fn read_doc(args: &ReadInput, ctx: &ToolCtx) -> Result<ToolOutput, ToolError> {
    if args.mode.unwrap_or_default() != InputMode::Auto
        || args.symbol.is_some()
        || !args.expand.is_empty()
        || args.pages.is_some()
        || !args.images.is_empty()
    {
        return Err(ToolError::invalid(
            "`mode`, `symbol`, `expand`, `pages` and `images` are not supported for pled://docs docs; use offset/limit",
        ));
    }
    let text = match args.path.strip_prefix(super::lazy::DOCS_PREFIX) {
        Some(name) => match ctx.tools.get(name.trim_end_matches(".md")) {
            Some(tool) => super::lazy::tool_doc(&tool.definition()),
            None => {
                return Err(ToolError::invalid(format!(
                    "no tool named '{}' here",
                    pled_harness_types::state::truncate_chars(name, 80)
                )));
            }
        },
        None => crate::docs::resolve(&args.path)?,
    };
    let offset = args.offset.unwrap_or(1);
    let limit = args.limit.unwrap_or(DEFAULT_LINE_LIMIT);
    let mut listing = Listing::new(false);
    for line in text.lines().skip(offset - 1).take(limit) {
        listing.push(offset - 1 + listing.count, line)?;
    }
    if let Some(note) = continuation(text.lines().count(), offset, listing.count) {
        let _ = write!(listing.text, "\n— {note}");
    }
    let preview = preview_body(&listing.text);
    Ok(ToolOutput::text(listing.text)
        .with_title(format!("Read {}", args.path))
        .with_preview(preview))
}

/// One formatter for all file selectors. Headers and markers never acquire
/// provenance, even if they look like a numbered source row.
pub(super) struct Listing {
    pub(super) text: String,
    rows: Rows,
    anchors: bool,
    count: usize,
    bytes: usize,
}

impl Listing {
    pub(super) fn new(anchors: bool) -> Self {
        Self {
            text: String::new(),
            rows: Rows::default(),
            anchors,
            count: 0,
            bytes: 0,
        }
    }

    pub(super) fn fits(&self, line: &str) -> bool {
        self.count < MAX_WINDOW_LINES
            && line.len() <= MAX_LINE_BYTES
            && self.bytes + line.len() <= MAX_WINDOW_BYTES
    }

    pub(super) fn push(&mut self, index: usize, line: &str) -> Result<(), ToolError> {
        let number = index + 1;
        if line.len() > MAX_LINE_BYTES {
            return Err(long_line(number));
        }
        if !self.fits(line) || self.text.len() > 2 * MAX_WINDOW_BYTES {
            return Err(ToolError::invalid(
                "read window too large; narrow the ranges with offset/limit",
            ));
        }
        if !self.text.is_empty() && !self.text.ends_with('\n') {
            self.text.push('\n');
        }
        let start = self.text.len();
        // A row clipped for display is no longer the file's line: it earns no provenance.
        let clipped =
            line.len() > MAX_DISPLAY_CHARS && line.chars().nth(MAX_DISPLAY_CHARS).is_some();
        if self.anchors {
            self.text.push_str(&annotated_line(number, line));
        } else if let Some((cut, _)) = line.char_indices().nth(MAX_DISPLAY_CHARS) {
            let _ = write!(self.text, "{number}\t{}… [truncated]", &line[..cut]);
        } else {
            let _ = write!(self.text, "{number}\t{line}");
        }
        if !clipped {
            self.rows.push(index, start..self.text.len());
        }
        self.count += 1;
        self.bytes += line.len();
        Ok(())
    }
}

#[cfg(test)]
#[path = "read_tests.rs"]
mod read_tests;

#[cfg(test)]
#[path = "read_docs_tests.rs"]
mod read_docs_tests;
