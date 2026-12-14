//! DOCX → Markdown reader.
//!
//! Reads `word/document.xml` from an OOXML package and emits compact Markdown:
//! headings (`#`/`##`/...) from `w:pStyle`, list items from `w:numPr`,
//! bold/italic via `w:b`/`w:i`, paragraphs separated by blank lines, and
//! tables as GFM pipe tables. Text comes only from `w:t`; tracked deletions
//! (`w:del`, `w:moveFrom`) and `mc:Fallback` copies are skipped. A table nested
//! in a cell is flattened into that cell's text (pipe tables cannot nest).
//!
//! Ported from plexify `apps/converter/src/parse_docx.rs`.

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::error::OfficeError;
use crate::ooxml::{self, append_text, attr_value};

pub fn to_markdown(bytes: &[u8]) -> Result<String, OfficeError> {
    to_markdown_with_limits(
        bytes,
        ooxml::MAX_ZIP_ENTRIES,
        ooxml::MAX_TOTAL_XML_BYTES,
        Caps::default(),
    )
}

/// Output-side caps: padded table size and total Markdown length.
#[derive(Clone, Copy)]
pub(crate) struct Caps {
    pub table_cells: usize,
    pub markdown_bytes: usize,
}

impl Default for Caps {
    fn default() -> Self {
        Self {
            table_cells: ooxml::MAX_TABLE_CELLS,
            markdown_bytes: ooxml::MAX_MARKDOWN_BYTES,
        }
    }
}

pub(crate) fn to_markdown_with_limits(
    bytes: &[u8],
    max_entries: usize,
    mut xml_budget: u64,
    caps: Caps,
) -> Result<String, OfficeError> {
    let mut zip = ooxml::open_with_limits(bytes, max_entries)?;
    let xml = ooxml::read_xml_with_budget(&mut zip, "word/document.xml", &mut xml_budget)?;
    render(&xml, caps)
}

#[derive(Clone, Copy, Default)]
struct RunState {
    bold: bool,
    italic: bool,
}

type Runs = Vec<(RunState, String)>;

fn flag_on(e: &BytesStart<'_>) -> bool {
    !matches!(
        attr_value(e, b"val").as_deref(),
        Some("0") | Some("false") | Some("off")
    )
}

/// One open `w:tbl`; nested tables stack.
#[derive(Default)]
struct TableState {
    rows: Vec<Vec<String>>,
    row: Vec<String>,
    cell_runs: Runs,
    in_cell: bool,
    width: usize,
}

impl TableState {
    /// Append `text` to the cell being filled (space-separated from earlier content).
    fn append_to_cell(&mut self, text: &str) {
        if let Some(cell) = self.row.last_mut()
            && !text.is_empty()
        {
            if !cell.is_empty() {
                cell.push(' ');
            }
            cell.push_str(text);
        }
    }

    fn end_row(&mut self, max_cells: usize) -> Result<(), OfficeError> {
        let row = std::mem::take(&mut self.row);
        self.width = self.width.max(row.len());
        self.rows.push(row);
        check_table_size(self.rows.len(), self.width, max_cells)
    }

    /// Text of every non-empty cell, for embedding in the parent cell.
    fn flattened(&self) -> String {
        let cells: Vec<&str> = self
            .rows
            .iter()
            .flatten()
            .map(String::as_str)
            .filter(|c| !c.is_empty())
            .collect();
        cells.join(" ")
    }
}

fn check_table_size(rows: usize, cols: usize, max_cells: usize) -> Result<(), OfficeError> {
    if rows.saturating_mul(cols) > max_cells {
        return Err(OfficeError::Limit(format!(
            "docx table exceeds {max_cells} cells ({rows} rows x {cols} columns)"
        )));
    }
    Ok(())
}

struct Renderer {
    caps: Caps,
    out: String,
    text: String,
    in_text: bool,
    /// Depth inside a skipped subtree (`w:del`, `w:moveFrom`, `mc:Fallback`); 0 = not skipping.
    skip_depth: usize,
    para_style: Option<String>,
    is_list_item: bool,
    para_runs: Runs,
    current_run: RunState,
    in_run_props: bool,
    in_para_props: bool,
    tables: Vec<TableState>,
}

impl Renderer {
    fn new(caps: Caps) -> Self {
        Self {
            caps,
            out: String::new(),
            text: String::new(),
            in_text: false,
            skip_depth: 0,
            para_style: None,
            is_list_item: false,
            para_runs: Vec::new(),
            current_run: RunState::default(),
            in_run_props: false,
            in_para_props: false,
            tables: Vec::new(),
        }
    }

    fn push_run(&mut self, state: RunState, text: String) {
        match self.tables.last_mut() {
            Some(t) if t.in_cell => t.cell_runs.push((state, text)),
            _ => self.para_runs.push((state, text)),
        }
    }

    fn reset_paragraph(&mut self) {
        self.para_runs.clear();
        self.para_style = None;
        self.is_list_item = false;
    }

    fn flush_paragraph(&mut self) -> Result<(), OfficeError> {
        flush_paragraph(
            &mut self.out,
            &self.para_style,
            self.is_list_item,
            &self.para_runs,
        );
        ooxml::check_markdown_len(self.out.len(), self.caps.markdown_bytes)
    }

    fn handle(&mut self, event: &Event<'_>) -> Result<(), OfficeError> {
        if self.skip_depth > 0 {
            match event {
                Event::Start(_) => self.skip_depth += 1,
                Event::End(_) => self.skip_depth -= 1,
                _ => {}
            }
            return Ok(());
        }
        if matches!(event, Event::Text(_) | Event::GeneralRef(_)) {
            if self.in_text {
                append_text(event, &mut self.text);
            }
            return Ok(());
        }
        if !self.text.is_empty() {
            let text = std::mem::take(&mut self.text);
            self.push_run(self.current_run, text);
        }
        match event {
            Event::Start(e) => self.start(e)?,
            Event::Empty(e) => self.empty(e),
            Event::End(e) => self.end(e.local_name().as_ref())?,
            _ => {}
        }
        Ok(())
    }

    fn start(&mut self, e: &BytesStart<'_>) -> Result<(), OfficeError> {
        match e.local_name().as_ref() {
            b"del" | b"moveFrom" | b"Fallback" => self.skip_depth = 1,
            b"t" => self.in_text = true,
            b"tbl" => {
                if self.tables.is_empty() {
                    self.flush_paragraph()?;
                    self.reset_paragraph();
                }
                self.tables.push(TableState::default());
            }
            b"tr" => {
                if let Some(t) = self.tables.last_mut() {
                    t.row.clear();
                }
            }
            b"tc" => {
                let max = self.caps.table_cells;
                if let Some(t) = self.tables.last_mut() {
                    t.in_cell = true;
                    t.cell_runs.clear();
                    t.row.push(String::new());
                    check_table_size(1, t.row.len(), max)?;
                }
            }
            b"p" => self.reset_paragraph(),
            b"pPr" => self.in_para_props = true,
            b"rPr" => self.in_run_props = true,
            _ => self.props(e),
        }
        Ok(())
    }

    fn empty(&mut self, e: &BytesStart<'_>) {
        if e.local_name().as_ref() == b"br" {
            self.push_run(RunState::default(), "\n".into());
        } else {
            self.props(e);
        }
    }

    /// Paragraph/run property elements (both `Start` and `Empty` forms).
    fn props(&mut self, e: &BytesStart<'_>) {
        match e.local_name().as_ref() {
            b"pStyle" if self.in_para_props => self.para_style = attr_value(e, b"val"),
            b"numPr" if self.in_para_props => self.is_list_item = true,
            b"b" if self.in_run_props => self.current_run.bold = flag_on(e),
            b"i" if self.in_run_props => self.current_run.italic = flag_on(e),
            _ => {}
        }
    }

    fn end(&mut self, name: &[u8]) -> Result<(), OfficeError> {
        match name {
            b"t" => self.in_text = false,
            b"pPr" => self.in_para_props = false,
            b"rPr" => self.in_run_props = false,
            b"r" => self.current_run = RunState::default(),
            b"p" => {
                match self.tables.last_mut() {
                    Some(t) if t.in_cell => {
                        let cell_text = collapse_runs(&t.cell_runs);
                        t.cell_runs.clear();
                        t.append_to_cell(&cell_text);
                    }
                    _ => self.flush_paragraph()?,
                }
                self.reset_paragraph();
            }
            b"tc" => {
                if let Some(t) = self.tables.last_mut() {
                    t.in_cell = false;
                }
            }
            b"tr" => {
                let max = self.caps.table_cells;
                if let Some(t) = self.tables.last_mut() {
                    t.end_row(max)?;
                }
            }
            b"tbl" => {
                if let Some(table) = self.tables.pop() {
                    match self.tables.last_mut() {
                        Some(parent) => parent.append_to_cell(&table.flattened()),
                        None => {
                            flush_table(&mut self.out, &table.rows);
                            ooxml::check_markdown_len(self.out.len(), self.caps.markdown_bytes)?;
                        }
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn render(xml: &str, caps: Caps) -> Result<String, OfficeError> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut renderer = Renderer::new(caps);
    loop {
        match reader.read_event() {
            Ok(Event::Eof) => break,
            Ok(event) => renderer.handle(&event)?,
            Err(_) => {
                return Err(OfficeError::Malformed("invalid docx document XML".into()));
            }
        }
    }
    let collapsed = collapse_newlines(renderer.out.trim());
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
