//! `pled doc read`: reads PDF and Office documents through the sandboxed
//! `pled doc-worker` child process (never parsing untrusted files in-process).

use std::fmt::Write as _;
use std::io::Write;
use std::path::Path;

use anyhow::Context;
use pled_harness_docworker::{DocRequest, OfficeRequest, WorkerLimits, run_office, run_worker};
use serde_json::{Value, json};

/// Document extensions routed to `pled-harness-office`.
const OFFICE_EXTS: &[&str] = &["docx", "pptx", "xlsx", "xlsm", "xls", "ods", "csv"];
/// Spreadsheet extensions that support `--sheet`.
const SHEET_EXTS: &[&str] = &["xlsx", "xlsm", "xls", "ods", "csv"];

/// Read `input` via `pled doc-worker` and write extracted Markdown (plus any
/// truncation/continuation notice) to `out`.
pub(super) fn run(
    input: &Path,
    pages: Option<&str>,
    sheet: Option<&str>,
    max_chars: Option<usize>,
    out: &mut impl Write,
) -> anyhow::Result<()> {
    let ext = input
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .ok_or_else(|| {
            anyhow::anyhow!(
                "unsupported document format '{}': expected .pdf, .docx, .pptx, .xlsx, .xlsm, .xls, .ods, or .csv",
                input.display()
            )
        })?;

    if ext == "pdf" {
        if sheet.is_some() {
            anyhow::bail!(
                "--sheet is only supported for spreadsheet files (.xlsx, .xlsm, .xls, .ods, .csv)"
            );
        }
        let text = read_pdf(input, pages)?;
        write_with_cap(out, &text, max_chars, true)?;
        return Ok(());
    }

    if !OFFICE_EXTS.contains(&ext.as_str()) {
        anyhow::bail!(
            "unsupported document format '.{ext}' for '{}': expected .pdf, .docx, .pptx, .xlsx, .xlsm, .xls, .ods, or .csv",
            input.display()
        );
    }
    if pages.is_some() {
        anyhow::bail!("--pages is only supported for .pdf files");
    }
    if sheet.is_some() && !SHEET_EXTS.contains(&ext.as_str()) {
        anyhow::bail!(
            "--sheet is only supported for spreadsheet files (.xlsx, .xlsm, .xls, .ods, .csv)"
        );
    }

    let req = OfficeRequest::new(input.to_path_buf(), ext);
    let converted = run_office(req, WorkerLimits::default())
        .with_context(|| format!("cannot read office document {}", input.display()))?;
    let mut text = match sheet {
        Some(name) => extract_sheet_section(&converted.markdown, name)?,
        None => converted.markdown,
    };
    if converted.truncated {
        text.push_str(
            "\n— the document is larger than the converter's text cap; its end is not available",
        );
    }
    write_with_cap(out, &text, max_chars, false)?;
    Ok(())
}

/// Call the sandboxed `doc-worker` with a PDF markdown job. Uses `DocRequest`'s
/// serde representation because `pled-harness` depends on `pled-harness-docworker`
/// without a direct `pled-harness-pdf` dependency.
fn read_pdf(input: &Path, pages: Option<&str>) -> anyhow::Result<String> {
    let mut job = json!({
        "kind": "pdf",
        "path": input,
        "mode": "markdown",
        "render_scanned": false,
    });
    if let Some(range) = pages
        && let Some(map) = job.as_object_mut()
    {
        map.insert("pages".to_string(), Value::String(range.to_string()));
    }
    let req: DocRequest = serde_json::from_value(json!({ "job": job }))
        .context("failed to construct PDF worker request")?;
    let response =
        run_worker(&req).with_context(|| format!("cannot read pdf {}", input.display()))?;
    let value = serde_json::to_value(response).context("failed to inspect PDF worker response")?;
    let md = value
        .get("pdf")
        .and_then(|v| v.get("markdown"))
        .ok_or_else(|| anyhow::anyhow!("unexpected worker response for PDF read"))?;
    format_pdf_markdown(input, md)
}

fn format_pdf_markdown(input: &Path, md: &Value) -> anyhow::Result<String> {
    let total_pages = md
        .get("total_pages")
        .and_then(Value::as_u64)
        .ok_or_else(|| anyhow::anyhow!("PDF worker response missing total_pages"))?
        as u32;
    let shown_pages = u32_vec(md.get("shown_pages"));
    let scanned_pages = u32_vec(md.get("scanned_pages"));
    let truncated_pages = md
        .get("truncated_pages")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let truncated_chars = md
        .get("truncated_chars")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let page_clipped = md
        .get("page_clipped")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let next_page = md
        .get("next_page")
        .and_then(Value::as_u64)
        .map(|p| p as u32);
    let body = md
        .get("markdown")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("PDF worker response missing markdown"))?;

    let shown = format_page_list(&shown_pages);
    let mut text = format!(
        "PDF {} (pages {shown} of {total_pages})\n\n{body}",
        input.display()
    );
    if !scanned_pages.is_empty() {
        let _ = write!(
            text,
            "\n— scanned page(s) {} have no extractable text layer",
            format_page_list(&scanned_pages)
        );
    }
    if (truncated_pages || truncated_chars)
        && let Some(next) = next_page
    {
        let end = next.saturating_add(19).min(total_pages);
        let range = if next == end {
            next.to_string()
        } else {
            format!("{next}-{end}")
        };
        let reason = if page_clipped {
            "the first page alone exceeded the output cap and was cut"
        } else if truncated_chars {
            "output cap reached"
        } else {
            "page cap reached"
        };
        let _ = write!(text, "\n— {reason}; continue with --pages {range}");
    }
    Ok(text)
}

fn u32_vec(value: Option<&Value>) -> Vec<u32> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_u64().and_then(|n| u32::try_from(n).ok()))
                .collect()
        })
        .unwrap_or_default()
}

/// Format a sorted slice of 1-based page numbers compactly, e.g. `"1-3,5"`.
pub(super) fn format_page_list(pages: &[u32]) -> String {
    let mut parts = Vec::new();
    let mut i = 0;
    while i < pages.len() {
        let start = pages[i];
        let mut end = start;
        while i + 1 < pages.len() && pages[i + 1] == end.saturating_add(1) {
            i += 1;
            end = pages[i];
        }
        if start == end {
            parts.push(start.to_string());
        } else {
            parts.push(format!("{start}-{end}"));
        }
        i += 1;
    }
    parts.join(",")
}

/// Extract a single worksheet's Markdown section (`## <name>` or `## <name> (hidden)`).
pub(super) fn extract_sheet_section(markdown: &str, target: &str) -> anyhow::Result<String> {
    let hidden_target = format!("{target} (hidden)");
    let mut available = Vec::new();
    let mut capture_start: Option<usize> = None;
    let mut offset = 0usize;

    for chunk in markdown.split_inclusive('\n') {
        let line = chunk.trim_end_matches(['\r', '\n']);
        if let Some(heading) = line.strip_prefix("## ") {
            if let Some(start) = capture_start {
                return Ok(markdown[start..offset].trim_end().to_string());
            }
            let clean = heading.strip_suffix(" (hidden)").unwrap_or(heading);
            available.push(clean);
            if heading == target || heading == hidden_target {
                capture_start = Some(offset);
            }
        }
        offset += chunk.len();
    }

    if let Some(start) = capture_start {
        return Ok(markdown[start..].trim_end().to_string());
    }

    let list = if available.is_empty() {
        "none".to_string()
    } else {
        available.join(", ")
    };
    anyhow::bail!("sheet '{target}' not found (available sheets: {list})")
}

/// Cap `text` at `max_chars` Unicode scalar values, returning the slice and an
/// optional truncation notice.
pub(super) fn truncate_chars(text: &str, max_chars: usize, is_pdf: bool) -> (&str, Option<String>) {
    let total = text.chars().count();
    if total <= max_chars {
        return (text, None);
    }
    let cut = text
        .char_indices()
        .nth(max_chars)
        .map_or(text.len(), |(i, _)| i);
    let hint = if is_pdf {
        "pass a larger --max-chars or narrow with --pages"
    } else {
        "pass a larger --max-chars"
    };
    (
        &text[..cut],
        Some(format!(
            "— truncated at {max_chars} chars ({total} total); {hint}"
        )),
    )
}

fn write_with_cap(
    out: &mut impl Write,
    text: &str,
    max_chars: Option<usize>,
    is_pdf: bool,
) -> anyhow::Result<()> {
    let (body, notice) = match max_chars {
        Some(cap) => truncate_chars(text, cap, is_pdf),
        None => (text, None),
    };
    out.write_all(body.as_bytes())?;
    if !body.is_empty() && !body.ends_with('\n') {
        out.write_all(b"\n")?;
    }
    if let Some(notice) = notice {
        writeln!(out, "{notice}")?;
    }
    Ok(())
}
