//! `edit`: hashline edits (anchors from `read`), with replacement by
//! `old_string` as the fallback form — exact, then lenient, or by regex — which
//! can also run across every file a glob names (`files`, see `edit_glob`).

use std::fmt::Write as _;
use std::path::Path;

use async_trait::async_trait;
use pled_harness_types::EditFormat;
use serde::Deserialize;
use serde_json::{Value, json};

use super::edit_match::Leniency;
use super::edit_replace::{self, FileText, Miss, Replace, Replaced};
use super::helpers::{
    ask_secret_read, canonicalize_best_effort, hashline_report, is_outside_workspace, parse_input,
    permission_title, preview_body, read_text_file, reject_nul_in_ops, rel_path,
};
use super::landing::{self, FileWrite};
use crate::hashline::{Applied, Op, apply_ops};
use crate::{
    PermissionSubject, Tool, ToolCtx, ToolError, ToolFileSnapshot, ToolKind, ToolOutput,
    WriteIntent,
};

pub const NAME: &str = "edit";

/// Characters of an applied diff shown back to the model after a lenient or
/// regex replacement, so it sees what its guess turned into.
const SHOWN_DIFF_CHARS: usize = 2_000;

/// The ledger's word on whether the agent has seen a file as it is now. Asked
/// at most once per call, and only when an edit cannot be applied as written:
/// the loose `old_string` strategies need it, and a failure leads with it.
pub(crate) struct Freshness<'a> {
    ctx: &'a ToolCtx,
    path: &'a Path,
    /// The file's text as the call read it.
    disk: &'a str,
    intent: WriteIntent,
    /// `Some(None)`: seen as it is; `Some(Some(why))`: the ledger's explanation.
    said: Option<Option<String>>,
}

impl<'a> Freshness<'a> {
    pub(crate) fn new(
        ctx: &'a ToolCtx,
        path: &'a Path,
        disk: &'a str,
        intent: WriteIntent,
    ) -> Self {
        Self {
            ctx,
            path,
            disk,
            intent,
            said: None,
        }
    }

    /// The ledger's explanation of what the agent has not seen (another agent's
    /// change, an external one, a file never read); `None` when it is in sync.
    async fn unseen(&mut self) -> Option<&str> {
        if self.said.is_none() {
            let checked = self
                .ctx
                .host
                .ledger_check(
                    &self.ctx.agent,
                    self.path,
                    self.intent,
                    Some(self.disk),
                    None,
                )
                .await;
            self.said = Some(match checked {
                Ok(_) => None,
                Err(ToolError::Failed(ledger)) => Some(ledger),
                Err(other) => Some(other.to_string()),
            });
        }
        self.said.as_ref().and_then(Option::as_deref)
    }

    /// `err`, led by who changed which lines when the agent has not seen them, and
    /// followed by the way out its edit format gives (rewrite the file with `write`).
    pub(crate) async fn explain(&mut self, err: String) -> String {
        let err = match whole_file_fallback(self.ctx.host.edit_format(), self.disk) {
            Some(hint) => format!("{err}\n{hint}"),
            None => err,
        };
        match self.unseen().await {
            Some(ledger) => format!("{ledger}\n\n{err}"),
            None => err,
        }
    }
}

/// What a failed edit adds for a model whose edit format falls back to whole-file
/// writes: always after a failed match, or when the file is under the format's limit.
fn whole_file_fallback(format: EditFormat, disk: &str) -> Option<&'static str> {
    const HINT: &str = "Do not retry the same block: read the file and rewrite it whole with \
                        `write`.";
    match format {
        EditFormat::StrReplaceThenWholeFile => Some(HINT),
        EditFormat::WholeFileUnder { lines } => {
            (disk.lines().count() < lines as usize).then_some(HINT)
        }
        EditFormat::StrReplace | EditFormat::WholeFile => None,
    }
}

/// An edit that could not be applied (stale anchor, `old_string` not found) may
/// have failed because another agent changed the file: when the ledger says so,
/// lead with who changed which lines and the fresh lines; otherwise return `err`.
pub(crate) async fn explain_failed_edit(
    ctx: &ToolCtx,
    full_path: &Path,
    current: &str,
    intent: WriteIntent,
    err: String,
) -> String {
    Freshness::new(ctx, full_path, current, intent)
        .explain(err)
        .await
}

/// One `old_string` replacement on `text`, as lenient as the ledger allows:
/// exact, line-ending, whitespace and indentation matching always; the loose
/// strategies (normalized punctuation, a fragment of a line, unescaping) only
/// when the agent has seen the file as it is now. A match is used only when it
/// is unique, or `occurrence`/`replace_all` says which. `label` (`edit #2: `)
/// leads a refusal, which is the model-facing `Err`; `rel` names the file.
pub(crate) async fn apply_replacement(
    fresh: &mut Freshness<'_>,
    text: &mut FileText,
    r: Replace<'_>,
    label: &str,
    rel: &str,
) -> Result<Replaced, String> {
    // ponytail: matching runs on the async worker, like `apply_ops`; every slow
    // part (diffs, anchor scoring, fragment regexes) is bounded. Move it to the
    // blocking pool if a profile shows stalls on multi-megabyte files.
    let strict = Leniency {
        fuzzy: true,
        loose: false,
    };
    match edit_replace::apply(text, r, strict, rel) {
        Ok(done) => return Ok(done),
        Err(Miss::Refused(why)) => return Err(fresh.explain(format!("{label}{why}")).await),
        Err(Miss::NotFound) => {}
    }
    let stale = fresh.unseen().await.is_some();
    if !stale && !r.regex {
        let loose = Leniency {
            fuzzy: true,
            loose: true,
        };
        match edit_replace::apply(text, r, loose, rel) {
            Ok(done) => return Ok(done),
            Err(Miss::Refused(why)) => return Err(fresh.explain(format!("{label}{why}")).await),
            Err(Miss::NotFound) => {}
        }
    }
    let why = edit_replace::not_found(text, r, rel, stale);
    Err(fresh.explain(format!("{label}{why}")).await)
}

/// The applied change as the model should see it after a lenient or regex
/// replacement: what was forgiven, then the diff (capped).
pub(crate) fn shown_change(notes: &[String], diff: &str) -> String {
    let mut out = String::new();
    for note in notes {
        let _ = write!(out, "\n{note}.");
    }
    let _ = write!(
        out,
        "\nThe change as applied:\n{}",
        pled_harness_types::truncate_head_tail(diff, SHOWN_DIFF_CHARS)
    );
    out
}

/// A unit struct (also constructible with `default()`): tests use the plain
/// value, so it carries no `DefinitionCache`; the registry's own definitions
/// cache covers the per-step cost.
#[derive(Default)]
pub struct EditTool;

#[derive(Deserialize, Default)]
#[serde(default)]
struct EditInput {
    path: String,
    /// Hashline form (preferred).
    ops: Vec<Op>,
    /// Legacy replacement form.
    old_string: String,
    new_string: String,
    replace_all: bool,
    regex: bool,
    occurrence: Option<usize>,
    /// Legacy form across files: a `glob` pattern instead of `path`.
    files: String,
}

impl EditInput {
    /// The call's shape is consistent; returns whether it is the legacy form.
    fn validate(&self) -> Result<bool, ToolError> {
        let legacy = !self.old_string.is_empty();
        if !self.ops.is_empty() {
            if legacy
                || !self.new_string.is_empty()
                || self.regex
                || self.replace_all
                || self.occurrence.is_some_and(|n| n > 0)
                || !self.files.is_empty()
            {
                return Err(ToolError::invalid(
                    "For anchor edits send only `path` and `ops`. For text replacement omit \
                     `ops` and send `old_string`, `new_string` and either `path` or `files`.",
                ));
            }
            if self.path.is_empty() {
                return Err(ToolError::invalid("anchor edits require `path` and `ops`"));
            }
            reject_nul_in_ops(&self.ops)?;
            return Ok(false);
        }
        if !legacy {
            return Err(ToolError::invalid(
                "Send `path` and nonempty `ops`, or omit `ops` and send a nonempty \
                 `old_string` with `new_string` and either `path` or `files`.",
            ));
        }
        match (self.path.is_empty(), self.files.is_empty()) {
            (false, false) => {
                return Err(ToolError::invalid("use either `path` or `files`, not both"));
            }
            (true, true) => return Err(ToolError::invalid("path cannot be empty")),
            _ => {}
        }
        if !self.files.is_empty() && self.occurrence.is_some() {
            return Err(ToolError::invalid(
                "`files` replaces every match in every file; occurrence is for one file",
            ));
        }
        match self.occurrence {
            Some(0) => return Err(ToolError::invalid("occurrence is 1-based")),
            Some(_) if self.replace_all => {
                return Err(ToolError::invalid(
                    "use either occurrence or replace_all, not both",
                ));
            }
            _ => {}
        }
        if self.new_string.contains('\0') || self.old_string.contains('\0') {
            return Err(ToolError::invalid("edit strings cannot contain NUL byte"));
        }
        Ok(true)
    }

    fn replace(&self) -> Replace<'_> {
        Replace {
            old: &self.old_string,
            new: &self.new_string,
            replace_all: self.replace_all,
            occurrence: self.occurrence,
            regex: self.regex,
        }
    }
}

/// How the new content was produced, for the model-visible summary.
enum Outcome {
    Hashline(Applied),
    Legacy(Replaced),
}

#[async_trait]
impl Tool for EditTool {
    fn name(&self) -> &str {
        NAME
    }

    fn description(&self) -> &str {
        include_str!("../prompts/edit.md").trim()
    }

    fn schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": {"type": "string"},
                "ops": {
                    "type": "array",
                    "minItems": 1,
                    "description": "Anchor edit (preferred): send only path and ops. Omit all replacement options.",
                    "items": {
                        "type": "object",
                        "required": ["op"],
                        "properties": {
                            "op": {"type": "string", "enum": ["replace", "insert_after", "insert_before", "delete"]},
                            "start": {"type": "string", "description": "First line anchor, e.g. `12#ab` (replace, delete)."},
                            "end": {"type": "string", "description": "Last line anchor, inclusive; defaults to start."},
                            "at": {"type": "string", "description": "Anchor to insert next to; `BOF`/`EOF` allowed."},
                            "lines": {"type": "array", "items": {"type": "string"}, "description": "New text, one item per line, no anchors."}
                        }
                    }
                },
                "old_string": {"type": "string", "description": "Text replacement: match this text and send new_string. Omit ops."},
                "new_string": {"type": "string", "description": "Fallback: replacement text."},
                "replace_all": {"type": "boolean", "default": false, "description": "Fallback: replace every match."},
                "regex": {"type": "boolean", "default": false, "description": "Fallback: old_string is a regex; new_string may use $1 / ${name}."},
                "occurrence": {"type": "integer", "minimum": 1, "description": "Text replacement in one file only: replace the Nth match. Omit with ops or replace_all."},
                "files": {"type": "string", "description": "Text replacement across files: glob instead of path. Replaces every match. Omit with ops."}
            }
        })
    }

    fn kind(&self) -> ToolKind {
        ToolKind::Edit
    }

    /// Permission title `Edit <path>`, detail = unified diff (context 3, capped);
    /// a credential or secret file is asked about first, as `read` asks; the
    /// whole read-modify-write runs under the ledger lock and the path's write
    /// lock, and the write lands atomically in a task that finishes even if the
    /// call is dropped (`landing`); output lists the changes and fresh anchors
    /// (or the replacement summary, plus the applied diff after a lenient or
    /// regex match); preview = the diff. `files` hands off to `edit_glob`.
    async fn call(&self, input: Value, ctx: &ToolCtx) -> Result<ToolOutput, ToolError> {
        let args = parse_input::<EditInput>(input)?;
        let legacy = args.validate()?;
        if !args.files.is_empty() {
            return super::edit_glob::call(ctx, &args.files, args.replace()).await;
        }

        let full_path = ctx.resolve(Path::new(&args.path));
        ask_secret_read(ctx, &args.path, &full_path).await?;
        // Read, ledger check and write all happen under the ledger lock and the
        // path's write lock (always taken in that order).
        let held = landing::lock(ctx, std::slice::from_ref(&full_path)).await?;
        let content = read_text_file(&full_path, &args.path).await?;
        let rel = rel_path(&full_path, &ctx.cwd);
        let intent = if legacy {
            WriteIntent::Edit
        } else {
            WriteIntent::Hashline
        };

        let (new_content, outcome) = if legacy {
            let mut text = FileText::parse(&content);
            let mut fresh = Freshness::new(ctx, &full_path, &content, intent);
            let done = apply_replacement(&mut fresh, &mut text, args.replace(), "", &rel)
                .await
                .map_err(ToolError::invalid)?;
            (text.render(), Outcome::Legacy(done))
        } else {
            let mut applied = match apply_ops(&content, &args.ops) {
                Ok(a) => a,
                Err(err) => {
                    let why =
                        explain_failed_edit(ctx, &full_path, &content, intent, err.to_string())
                            .await;
                    return Err(ToolError::invalid(why));
                }
            };
            let new_content = std::mem::take(&mut applied.content);
            (new_content, Outcome::Hashline(applied))
        };
        let _borrow = ctx
            .host
            .ledger_acquire_borrow(
                &ctx.agent,
                &full_path,
                crate::host::BorrowMode::Exclusive,
                None,
                None,
                Some(content.as_str()),
                Some(new_content.as_str()),
            )
            .await?;
        let pass = ctx
            .host
            .ledger_check(
                &ctx.agent,
                &full_path,
                intent,
                Some(content.as_str()),
                Some(new_content.as_str()),
            )
            .await?;

        let outside = is_outside_workspace(&full_path, &ctx.cwd);

        // Diff, stat and the hashline report are CPU work proportional to the file:
        // compute them together off the async worker. The contents move in and back out.
        let (diff, stat, report, content, new_content) = {
            let rel = rel.clone();
            tokio::task::spawn_blocking(move || {
                let mut new_content = new_content;
                let (diff, stat) =
                    pled_harness_render::unified_diff(&content, &new_content, &rel, 3);
                let report = match outcome {
                    Outcome::Legacy(done) => {
                        let mut report = format!("Edited {rel}: {}", done.summary);
                        if done.show_diff {
                            let notes: Vec<String> =
                                done.note.map(str::to_string).into_iter().collect();
                            report.push_str(&shown_change(&notes, &diff));
                        }
                        report
                    }
                    Outcome::Hashline(mut applied) => {
                        applied.content = std::mem::take(&mut new_content);
                        let report = hashline_report(&rel, &applied);
                        new_content = std::mem::take(&mut applied.content);
                        report
                    }
                };
                (diff, stat, report, content, new_content)
            })
            .await
            .map_err(|e| ToolError::failed(e.to_string()))?
        };

        let detail = crate::registry::cap_output_bytes(
            diff.as_str(),
            crate::registry::MAX_PERMISSION_DETAIL_BYTES,
        )
        .into_owned();
        ctx.require_permission_on(
            Some(PermissionSubject::Paths(vec![full_path.clone()])),
            permission_title("Edit", &rel, outside),
            detail,
            None,
        )
        .await?;

        let mut text = report;
        if let Some(note) = pass.note {
            text.push_str("\n\n");
            text.push_str(&note);
        }
        // `content` was read under this call's write lock and the write below
        // lands `new_content`'s exact bytes (moved back out of the diff closure
        // above; the snapshot clones the write struct's copy, one bounded copy).
        let write = FileWrite {
            full_path: full_path.clone(),
            rel: rel.clone(),
            original: None,
            new: new_content,
            create_parent: false,
        };
        let snapshot = ToolFileSnapshot {
            path: full_path.clone(),
            canonical: canonicalize_best_effort(&full_path),
            before: Some(content),
            after: Some(write.new.clone()),
        };
        landing::land(ctx, NAME, vec![write], held, text.clone()).await?;
        Ok(ToolOutput::text(text)
            .with_title(format!("Edit {rel}"))
            .with_preview(preview_body(&diff))
            .with_diff(stat)
            .with_files(vec![snapshot]))
    }
}

#[cfg(test)]
#[path = "edit_tests.rs"]
mod edit_tests;
