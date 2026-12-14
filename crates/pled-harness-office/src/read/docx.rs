//! DOCX → Markdown reader.
//!
//! Reads `word/document.xml` from an OOXML package and emits compact Markdown:
//! headings (`#`/`##`/...) from `w:pStyle`, list items from `w:numPr`,
//! bold/italic via `w:b`/`w:i`, paragraphs separated by blank lines, and
//! tables as GFM pipe tables.
//!
//! Ported from plexify `apps/converter/src/parse_docx.rs`.

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::error::OfficeError;
use crate::ooxml::{self, append_text, attr_value};

pub fn to_markdown(bytes: &[u8]) -> Result<String, OfficeError> {
    to_markdown_with_limits(bytes, ooxml::MAX_ZIP_ENTRIES, ooxml::MAX_TOTAL_XML_BYTES)
}

pub(crate) fn to_markdown_with_limits(
    bytes: &[u8],
    max_entries: usize,
    mut xml_budget: u64,
) -> Result<String, OfficeError> {
    let mut zip = ooxml::open_with_limits(bytes, max_entries)?;
    let xml = ooxml::read_xml_with_budget(&mut zip, "word/document.xml", &mut xml_budget)?;
    render(&xml)
}

#[derive(Clone, Copy, Default)]
struct RunState {
    bold: bool,
    italic: bool,
}

fn flag_on(e: &BytesStart<'_>) -> bool {
    !matches!(
        attr_value(e, b"val").as_deref(),
        Some("0") | Some("false") | Some("off")
    )
}

fn render(xml: &str) -> Result<String, OfficeError> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);

    let mut out = String::new();
    let mut text = String::new();

    let mut para_style: Option<String> = None;
    let mut is_list_item = false;
    let mut para_runs: Vec<(RunState, String)> = Vec::new();

    let mut current_run = RunState::default();
    let mut in_run_props = false;
    let mut in_para_props = false;

    let mut in_table = false;
    let mut table_rows: Vec<Vec<String>> = Vec::new();
    let mut current_row: Vec<String> = Vec::new();
    let mut current_cell_runs: Vec<(RunState, String)> = Vec::new();
    let mut in_cell = false;

    loop {
        let event = reader.read_event();
        if let Ok(e @ (Event::Text(_) | Event::GeneralRef(_))) = &event {
            append_text(e, &mut text);
            continue;
        }
        if !text.is_empty() {
            let runs = if in_cell {
                &mut current_cell_runs
            } else {
                &mut para_runs
            };
            runs.push((current_run, std::mem::take(&mut text)));
        }
        match &event {
            Ok(Event::Start(e)) => match e.local_name().as_ref() {
                b"tbl" => {
                    flush_paragraph(&mut out, &para_style, is_list_item, &para_runs);
                    para_runs.clear();
                    para_style = None;
                    is_list_item = false;
                    in_table = true;
                    table_rows.clear();
                }
                b"tr" if in_table => {
                    current_row.clear();
                }
                b"tc" if in_table => {
                    in_cell = true;
                    current_cell_runs.clear();
                    current_row.push(String::new());
                }
                b"p" => {
                    para_runs.clear();
                    para_style = None;
                    is_list_item = false;
                }
                b"pPr" => in_para_props = true,
                b"rPr" => in_run_props = true,
                b"pStyle" if in_para_props => {
                    para_style = attr_value(e, b"val");
                }
                b"numPr" if in_para_props => {
                    is_list_item = true;
                }
                b"b" if in_run_props => current_run.bold = flag_on(e),
                b"i" if in_run_props => current_run.italic = flag_on(e),
                _ => {}
            },
            Ok(Event::Empty(e)) => match e.local_name().as_ref() {
                b"pStyle" if in_para_props => {
                    para_style = attr_value(e, b"val");
                }
                b"numPr" if in_para_props => {
                    is_list_item = true;
                }
                b"b" if in_run_props => current_run.bold = flag_on(e),
                b"i" if in_run_props => current_run.italic = flag_on(e),
                b"br" => {
                    let target = if in_cell {
                        &mut current_cell_runs
                    } else {
                        &mut para_runs
                    };
                    target.push((RunState::default(), "\n".into()));
                }
                _ => {}
            },
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                b"pPr" => in_para_props = false,
                b"rPr" => in_run_props = false,
                b"r" => {
                    current_run = RunState::default();
                }
                b"p" => {
                    if in_cell {
                        let cell_text = collapse_runs(&current_cell_runs);
                        current_cell_runs.clear();
                        if let Some(cell) = current_row.last_mut()
                            && !cell_text.is_empty()
                        {
                            if !cell.is_empty() {
                                cell.push(' ');
                            }
                            cell.push_str(&cell_text);
                        }
                    } else {
                        flush_paragraph(&mut out, &para_style, is_list_item, &para_runs);
                    }
                    para_runs.clear();
                    para_style = None;
                    is_list_item = false;
                }
                b"tc" if in_table => {
                    in_cell = false;
                }
                b"tr" if in_table => {
                    table_rows.push(std::mem::take(&mut current_row));
                }
                b"tbl" => {
                    flush_table(&mut out, &table_rows);
                    table_rows.clear();
                    in_table = false;
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(_) => {
                return Err(OfficeError::Malformed("invalid docx document XML".into()));
            }
            _ => {}
        }
    }

    let collapsed = collapse_newlines(out.trim());
    Ok(format!("{collapsed}\n"))
}

pub(crate) fn collapse_newlines(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut consecutive_newlines = 0usize;
    for ch in s.chars() {
        if ch == '\n' {
            consecutive_newlines += 1;
            if consecutive_newlines <= 2 {
                out.push('\n');
            }
        } else {
            consecutive_newlines = 0;
            out.push(ch);
        }
    }
    out
}

fn collapse_runs(runs: &[(RunState, String)]) -> String {
    let mut out = String::new();
    for (state, text) in runs {
        if text.is_empty() {
            continue;
        }
        if state.bold && state.italic {
            out.push_str("***");
            out.push_str(text);
            out.push_str("***");
        } else if state.bold {
            out.push_str("**");
            out.push_str(text);
            out.push_str("**");
        } else if state.italic {
            out.push('*');
            out.push_str(text);
            out.push('*');
        } else {
            out.push_str(text);
        }
    }
    out
}

fn flush_paragraph(
    out: &mut String,
    style: &Option<String>,
    is_list_item: bool,
    runs: &[(RunState, String)],
) {
    let text = collapse_runs(runs);
    if text.trim().is_empty() {
        out.push('\n');
        return;
    }
    if let Some(s) = style.as_deref()
        && let Some(level) = heading_level(s)
    {
        for _ in 0..level {
            out.push('#');
        }
        out.push(' ');
        out.push_str(text.trim_end());
        out.push_str("\n\n");
        return;
    }
    if is_list_item {
        out.push_str("- ");
        out.push_str(text.trim_end());
        out.push('\n');
        return;
    }
    out.push_str(text.trim_end());
    out.push_str("\n\n");
}

fn heading_level(style_id: &str) -> Option<usize> {
    let lower = style_id.to_lowercase();
    let trimmed = lower
        .strip_prefix("heading")
        .or_else(|| lower.strip_prefix("заголовок"))?;
    trimmed
        .trim()
        .parse::<usize>()
        .ok()
        .filter(|n| (1..=6).contains(n))
}

fn flush_table(out: &mut String, rows: &[Vec<String>]) {
    if rows.is_empty() {
        return;
    }
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    if cols == 0 {
        return;
    }
    push_md_row(out, &rows[0], cols);
    out.push('|');
    for _ in 0..cols {
        out.push_str(" --- |");
    }
    out.push('\n');
    for r in rows.iter().skip(1) {
        push_md_row(out, r, cols);
    }
    out.push('\n');
}

fn push_md_row(out: &mut String, row: &[String], cols: usize) {
    out.push('|');
    for i in 0..cols {
        let cell = row.get(i).map(String::as_str).unwrap_or("");
        out.push(' ');
        out.push_str(&cell.replace('|', "\\|").replace('\n', " "));
        out.push_str(" |");
    }
    out.push('\n');
}

#[cfg(test)]
#[path = "docx_tests.rs"]
mod docx_tests;
