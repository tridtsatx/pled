//! Spreadsheet and CSV reader: XLSX / XLS / ODS / CSV → structured tables or Markdown.
//!
//! Enforces plexify's safety budgets: 20 MiB file cap, 100 000 non-blank rows,
//! 100 000 cells (including dense padding), 64 sheets, ZIP bomb prechecks, and
//! streaming XLSX reads via `calamine`.
//!
//! Ported from plexify `apps/converter/src/table.rs`.

use std::fmt::Write as _;
use std::io::Cursor;
use std::panic::{AssertUnwindSafe, catch_unwind};

use calamine::{Data, Ods, Reader, SheetType, SheetVisible, Xls, Xlsx};
use serde::{Deserialize, Serialize};

use crate::error::OfficeError;
use crate::ooxml;

/// Hard ceilings; per-request options can only lower them.
pub const MAX_FILE_BYTES: usize = ooxml::MAX_FILE_BYTES;
pub const MAX_ROWS: usize = 100_000;
pub const MAX_CELLS: usize = 100_000;
pub const MAX_SHEETS: usize = 64;

/// Optional per-request budgets, all clamped to the ceilings above.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableOptions {
    pub max_rows: Option<usize>,
    pub max_cells: Option<usize>,
    pub max_sheets: Option<usize>,
    /// CSV only: single-character delimiter override; absent means auto-detect.
    pub delimiter: Option<String>,
}

struct Limits {
    rows: usize,
    cells: usize,
    sheets: usize,
}

impl Limits {
    fn from_opts(o: &TableOptions) -> Self {
        let clamp = |v: Option<usize>, max: usize| v.map_or(max, |v| v.clamp(1, max));
        Self {
            rows: clamp(o.max_rows, MAX_ROWS),
            cells: clamp(o.max_cells, MAX_CELLS),
            sheets: clamp(o.max_sheets, MAX_SHEETS),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Table {
    pub name: String,
    pub hidden: bool,
    /// `"1900"`, `"1904"`, or `"none"`.
    pub date_system: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encoding: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delimiter: Option<String>,
    /// 1-based source row (sheet row / CSV line) of each entry in `rows`.
    pub row_numbers: Vec<u32>,
    /// Dense non-blank rows; `rows[0]` is the header.
    pub rows: Vec<Vec<TableCell>>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct TableCell {
    /// `text` | `number` | `date` | `isodate` | `bool` | `error` | `empty`.
    pub t: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub v: Option<String>,
}

impl TableCell {
    fn empty() -> Self {
        Self {
            t: "empty",
            v: None,
        }
    }

    fn of(t: &'static str, v: String) -> Self {
        Self { t, v: Some(v) }
    }

    fn is_blank(&self) -> bool {
        match (self.t, self.v.as_deref()) {
            ("empty", _) => true,
            ("text", Some(v)) => v.trim().is_empty(),
            _ => false,
        }
    }
}

struct Budget<'a> {
    limits: &'a Limits,
    rows: usize,
    cells: usize,
}

impl Budget<'_> {
    fn row(&mut self) -> Result<(), OfficeError> {
        self.rows += 1;
        if self.rows > self.limits.rows {
            return Err(OfficeError::Limit(format!(
                "spreadsheet exceeds {} row limit",
                self.limits.rows
            )));
        }
        Ok(())
    }

    fn cells(&mut self, n: usize) -> Result<(), OfficeError> {
        self.cells = self.cells.saturating_add(n);
        if self.cells > self.limits.cells {
            return Err(OfficeError::Limit(format!(
                "spreadsheet exceeds {} cell limit",
                self.limits.cells
            )));
        }
        Ok(())
    }
}

type Sparse = Vec<(u32, Vec<(u32, TableCell)>)>;

/// Parse a spreadsheet or CSV into bounded `Table` values.
pub fn read_tables(
    raw: &[u8],
    format: &str,
    options: &TableOptions,
) -> Result<Vec<Table>, OfficeError> {
    ooxml::check_file_size(raw)?;
    let limits = Limits::from_opts(options);
    // Catch panics from third-party spreadsheet parsers without mutating the process panic hook.
    match catch_unwind(AssertUnwindSafe(|| {
        read_inner(raw, format, options, &limits)
    })) {
        Ok(res) => res,
        Err(_) => Err(OfficeError::Malformed("spreadsheet parser panicked".into())),
    }
}

/// Read a spreadsheet or CSV and render all worksheets as compact Markdown pipe tables.
pub fn to_markdown(
    raw: &[u8],
    format: &str,
    options: &TableOptions,
) -> Result<String, OfficeError> {
    let tables = read_tables(raw, format, options)?;
    tables_to_markdown(&tables)
}

/// Render parsed tables as compact GFM Markdown; fails with `Limit` past
/// [`ooxml::MAX_MARKDOWN_BYTES`].
pub fn tables_to_markdown(tables: &[Table]) -> Result<String, OfficeError> {
    tables_to_markdown_capped(tables, ooxml::MAX_MARKDOWN_BYTES)
}

fn tables_to_markdown_capped(tables: &[Table], max_bytes: usize) -> Result<String, OfficeError> {
    let mut out = String::new();
    for (idx, table) in tables.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        if table.hidden {
            let _ = writeln!(out, "## {} (hidden)\n", table.name);
        } else {
            let _ = writeln!(out, "## {}\n", table.name);
        }
        if table.rows.is_empty() {
            out.push_str("[Empty sheet]\n");
            continue;
        }
        let cols = table.rows.iter().map(Vec::len).max().unwrap_or(0);
        if cols == 0 {
            out.push_str("[Empty sheet]\n");
            continue;
        }
        push_md_row(&mut out, &table.rows[0], cols, table.date_system);
        out.push('|');
        for _ in 0..cols {
            out.push_str(" --- |");
        }
        out.push('\n');
        for row in table.rows.iter().skip(1) {
            push_md_row(&mut out, row, cols, table.date_system);
            ooxml::check_markdown_len(out.len(), max_bytes)?;
        }
        ooxml::check_markdown_len(out.len(), max_bytes)?;
    }
    Ok(out)
}

fn push_md_row(out: &mut String, row: &[TableCell], cols: usize, date_system: &str) {
    out.push('|');
    for i in 0..cols {
        out.push(' ');
        if let Some(cell) = row.get(i) {
            let rendered = format_cell_markdown(cell, date_system);
            out.push_str(&rendered.replace('|', "\\|").replace(['\r', '\n'], " "));
        }
        out.push_str(" |");
    }
    out.push('\n');
}

fn format_cell_markdown(cell: &TableCell, date_system: &str) -> String {
    let Some(v) = cell.v.as_deref() else {
        return String::new();
    };
    if cell.t == "date"
        && let Ok(serial) = v.parse::<f64>()
        && let Some(iso) = excel_serial_to_iso(serial, date_system == "1904")
    {
        return iso;
    }
    v.to_string()
}

/// Convert an Excel serial date (1900 or 1904 epoch) to `YYYY-MM-DD` (plus `HH:MM:SS` if present).
fn excel_serial_to_iso(serial: f64, is_1904: bool) -> Option<String> {
    if !serial.is_finite() || serial < 0.0 || serial > 3_000_000.0 {
        return None;
    }
    let whole_days = serial.floor() as i64;
    let frac = serial - (whole_days as f64);
    // Unix epoch (1970-01-01) is serial 25569 in 1900 system (accounting for Excel's 1900-02-29 bug),
    // and serial 24107 in 1904 system.
    let unix_days = if is_1904 {
        whole_days - 24_107
    } else if whole_days == 60 {
        // Excel's fictitious 1900-02-29.
        return Some("1900-02-29".into());
    } else if whole_days < 60 {
        whole_days - 25_568
    } else {
        whole_days - 25_569
    };
    let (year, month, day) = civil_from_days(unix_days);
    let secs = (frac * 86_400.0).round() as u32;
    if secs > 0 && secs < 86_400 {
        let h = secs / 3600;
        let m = (secs % 3600) / 60;
        let s = secs % 60;
        Some(format!(
            "{year:04}-{month:02}-{day:02} {h:02}:{m:02}:{s:02}"
        ))
    } else {
        Some(format!("{year:04}-{month:02}-{day:02}"))
    }
}

/// Howard Hinnant's civil-from-days algorithm (days since 1970-01-01).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m as u32, d as u32)
}

fn read_inner(
    raw: &[u8],
    format: &str,
    options: &TableOptions,
    limits: &Limits,
) -> Result<Vec<Table>, OfficeError> {
    let mut budget = Budget {
        limits,
        rows: 0,
        cells: 0,
    };
    match format {
        "csv" => Ok(vec![csv_table(raw, options, &mut budget)?]),
        "xlsx" | "xlsm" | "xls" | "ods" => {
            if raw.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
                workbook(Xls::new(Cursor::new(raw)), limits, &mut budget, "1900")
            } else if raw.starts_with(b"PK") {
                // Validate ZIP central directory before calamine inflates anything.
                let _ = ooxml::open_with_limits(raw, ooxml::MAX_ZIP_ENTRIES)?;
                if let Ok(x) = Xlsx::new(Cursor::new(raw)) {
                    return xlsx_workbook(x, limits, &mut budget);
                }
                workbook(Ods::new(Cursor::new(raw)), limits, &mut budget, "none")
            } else {
                Err(OfficeError::Malformed(
                    "not a valid spreadsheet container".into(),
                ))
            }
        }
        other => Err(OfficeError::UnsupportedFormat(format!(
            "unsupported spreadsheet format '{other}'"
        ))),
    }
}

fn wb_err<E>(_: E) -> OfficeError {
    OfficeError::Malformed("failed to parse spreadsheet".into())
}

fn workbook<RS: std::io::Read + std::io::Seek, R: Reader<RS>>(
    opened: Result<R, R::Error>,
    limits: &Limits,
    budget: &mut Budget<'_>,
    date_system: &'static str,
) -> Result<Vec<Table>, OfficeError> {
    let mut wb = opened.map_err(wb_err)?;
    let sheets = sheet_list(wb.sheets_metadata(), limits)?;
    let mut tables = Vec::new();
    for (name, hidden) in sheets {
        let range = wb.worksheet_range(&name).map_err(wb_err)?;
        let mut sparse: Sparse = Vec::new();
        if let Some((r0, c0)) = range.start() {
            for (r, c, v) in range.used_cells() {
                push_cell(
                    &mut sparse,
                    r0 + r as u32 + 1,
                    c0 + c as u32,
                    cell_of(v),
                    budget,
                )?;
            }
        }
        tables.push(densify(name, hidden, date_system, sparse, budget)?);
    }
    Ok(tables)
}

fn xlsx_workbook(
    mut wb: Xlsx<Cursor<&[u8]>>,
    limits: &Limits,
    budget: &mut Budget<'_>,
) -> Result<Vec<Table>, OfficeError> {
    let sheets = sheet_list(wb.sheets_metadata(), limits)?;
    let date_system = if wb.has_1904_epoch() { "1904" } else { "1900" };
    let mut tables = Vec::new();
    for (name, hidden) in sheets {
        let mut reader = wb.worksheet_cells_reader(&name).map_err(wb_err)?;
        let mut sparse: Sparse = Vec::new();
        while let Some(cell) = reader.next_cell_with_formula().map_err(wb_err)? {
            let (r, c) = cell.pos;
            let mut value = cell_of(&Data::from(cell.value));
            // A formula saved without its cached result (as `pled doc build` writes
            // them; Excel computes on open) would read as an empty cell.
            if value.is_blank()
                && let Some(formula) = cell.formula
            {
                value = TableCell::of("formula", format!("={formula}"));
            }
            push_cell(&mut sparse, r + 1, c, value, budget)?;
        }
        tables.push(densify(name, hidden, date_system, sparse, budget)?);
    }
    Ok(tables)
}

fn sheet_list(
    meta: &[calamine::Sheet],
    limits: &Limits,
) -> Result<Vec<(String, bool)>, OfficeError> {
    let sheets: Vec<_> = meta
        .iter()
        .filter(|s| s.typ == SheetType::WorkSheet)
        .map(|s| (s.name.clone(), s.visible != SheetVisible::Visible))
        .collect();
    if sheets.len() > limits.sheets {
        return Err(OfficeError::Limit(format!(
            "workbook has {} sheets, exceeding {} sheet limit",
            sheets.len(),
            limits.sheets
        )));
    }
    if sheets.is_empty() {
        return Err(OfficeError::Malformed(
            "workbook contains no worksheets".into(),
        ));
    }
    Ok(sheets)
}

fn push_cell(
    sparse: &mut Sparse,
    row: u32,
    col: u32,
    cell: TableCell,
    budget: &mut Budget<'_>,
) -> Result<(), OfficeError> {
    if cell.is_blank() {
        return Ok(());
    }
    budget.cells(1)?;
    match sparse.last_mut() {
        Some((r, cells)) if *r == row => cells.push((col, cell)),
        _ => {
            budget.row()?;
            sparse.push((row, vec![(col, cell)]));
        }
    }
    Ok(())
}

fn densify(
    name: String,
    hidden: bool,
    date_system: &'static str,
    sparse: Sparse,
    budget: &mut Budget<'_>,
) -> Result<Table, OfficeError> {
    let width = sparse
        .iter()
        .flat_map(|(_, cells)| cells.iter().map(|(c, _)| *c as usize + 1))
        .max()
        .unwrap_or(0);
    let filled: usize = sparse.iter().map(|(_, c)| c.len()).sum();
    budget.cells(sparse.len().saturating_mul(width).saturating_sub(filled))?;
    let mut row_numbers = Vec::with_capacity(sparse.len());
    let mut rows = Vec::with_capacity(sparse.len());
    for (n, cells) in sparse {
        let mut row = vec![TableCell::empty(); width];
        for (c, cell) in cells {
            row[c as usize] = cell;
        }
        row_numbers.push(n);
        rows.push(row);
    }
    Ok(Table {
        name,
        hidden,
        date_system,
        encoding: None,
        delimiter: None,
        row_numbers,
        rows,
    })
}

fn num(f: f64) -> TableCell {
    if !f.is_finite() {
        return TableCell::of("error", "#NUM!".into());
    }
    let s = if f == 0.0 {
        "0".to_string()
    } else {
        f.to_string()
    };
    TableCell::of("number", s)
}

fn cell_of(d: &Data) -> TableCell {
    match d {
        Data::Empty => TableCell::empty(),
        Data::String(s) => TableCell::of("text", s.clone()),
        Data::Int(i) => TableCell::of("number", i.to_string()),
        Data::Float(f) => num(*f),
        Data::Bool(b) => TableCell::of("bool", b.to_string()),
        Data::DateTime(dt) if dt.is_datetime() => TableCell::of("date", dt.as_f64().to_string()),
        Data::DateTime(dt) => num(dt.as_f64()),
        Data::DateTimeIso(s) => TableCell::of("isodate", s.clone()),
        Data::DurationIso(s) => TableCell::of("text", s.clone()),
        Data::Error(e) => TableCell::of("error", e.to_string()),
    }
}

fn csv_table(
    raw: &[u8],
    options: &TableOptions,
    budget: &mut Budget<'_>,
) -> Result<Table, OfficeError> {
    let (text, encoding) = decode_text(raw)?;
    if text.contains('\0') {
        return Err(OfficeError::Encoding("NUL byte in CSV input".into()));
    }
    let delimiter = match &options.delimiter {
        Some(d) => {
            let mut it = d.chars();
            match (it.next(), it.next()) {
                (Some(c), None) if !matches!(c, '"' | '\r' | '\n' | ' ' | '\u{a0}' | '\0') => c,
                _ => {
                    return Err(OfficeError::Validation(
                        "CSV delimiter must be a single non-quote, non-space character".into(),
                    ));
                }
            }
        }
        None => detect_delimiter(&text),
    };
    let parsed = parse_strict(&text, delimiter)?;
    let mut row_numbers = Vec::new();
    let mut rows = Vec::new();
    for (line, fields) in parsed {
        budget.row()?;
        budget.cells(fields.len())?;
        row_numbers.push(line);
        rows.push(
            fields
                .into_iter()
                .map(|f| TableCell::of("text", f))
                .collect(),
        );
    }
    Ok(Table {
        name: "CSV".into(),
        hidden: false,
        date_system: "none",
        encoding: Some(encoding),
        delimiter: Some(delimiter.to_string()),
        row_numbers,
        rows,
    })
}

fn decode_text(raw: &[u8]) -> Result<(String, &'static str), OfficeError> {
    if let Some(rest) = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return std::str::from_utf8(rest)
            .map(|s| (s.to_string(), "utf-8"))
            .map_err(|_| OfficeError::Encoding("invalid UTF-8 after BOM".into()));
    }
    for (bom, enc, label) in [
        (&[0xFF, 0xFE][..], encoding_rs::UTF_16LE, "utf-16le"),
        (&[0xFE, 0xFF][..], encoding_rs::UTF_16BE, "utf-16be"),
    ] {
        if let Some(rest) = raw.strip_prefix(bom) {
            let (s, had_errors) = enc.decode_without_bom_handling(rest);
            if had_errors {
                return Err(OfficeError::Encoding(format!("invalid {label} text")));
            }
            return Ok((s.into_owned(), label));
        }
    }
    match std::str::from_utf8(raw) {
        Ok(s) => Ok((s.to_string(), "utf-8")),
        Err(_) => {
            let (s, _, _) = encoding_rs::WINDOWS_1251.decode(raw);
            Ok((s.into_owned(), "windows-1251"))
        }
    }
}

pub(crate) fn detect_delimiter(text: &str) -> char {
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let mut counts = [(';', 0usize), (',', 0), ('\t', 0), ('|', 0)];
    let mut quoted = false;
    for ch in line.chars() {
        if ch == '"' {
            quoted = !quoted;
        } else if !quoted && let Some(c) = counts.iter_mut().find(|(d, _)| *d == ch) {
            c.1 += 1;
        }
    }
    counts
        .iter()
        .fold(
            (';', 0),
            |best, &(d, n)| if n > best.1 { (d, n) } else { best },
        )
        .0
}

pub(crate) fn parse_strict(
    text: &str,
    delimiter: char,
) -> Result<Vec<(u32, Vec<String>)>, OfficeError> {
    let mut rows: Vec<(u32, Vec<String>)> = Vec::new();
    let mut fields: Vec<String> = Vec::new();
    let mut field = String::new();
    let (mut quoted, mut closed, mut touched) = (false, false, false);
    let mut line: u32 = 1;
    let mut it = text.chars().peekable();

    fn end_row(
        rows: &mut Vec<(u32, Vec<String>)>,
        fields: &mut Vec<String>,
        field: &mut String,
        line: u32,
    ) {
        fields.push(std::mem::take(field));
        if fields.len() == 1 && fields[0].is_empty() {
            fields.clear();
        } else {
            rows.push((line, std::mem::take(fields)));
        }
    }
    let malformed = || OfficeError::Malformed("malformed CSV structure".into());

    while let Some(c) = it.next() {
        if quoted {
            match c {
                '"' if it.peek() == Some(&'"') => {
                    it.next();
                    field.push('"');
                }
                '"' => {
                    quoted = false;
                    closed = true;
                }
                '\r' | '\n' => return Err(malformed()),
                _ => field.push(c),
            }
            continue;
        }
        let newline = c == '\r' || c == '\n';
        if closed {
            if c == delimiter {
                fields.push(std::mem::take(&mut field));
                closed = false;
                touched = true;
            } else if newline {
                end_row(&mut rows, &mut fields, &mut field, line);
                closed = false;
                touched = false;
            } else {
                return Err(malformed());
            }
        } else if c == '"' {
            if !field.is_empty() {
                return Err(malformed());
            }
            quoted = true;
            touched = true;
        } else if c == delimiter {
            fields.push(std::mem::take(&mut field));
            touched = true;
        } else if newline {
            end_row(&mut rows, &mut fields, &mut field, line);
            touched = false;
        } else {
            field.push(c);
            touched = true;
        }
        if newline && !quoted {
            if c == '\r' && it.peek() == Some(&'\n') {
                it.next();
            }
            line += 1;
        }
    }
    if quoted {
        return Err(malformed());
    }
    if closed || touched {
        end_row(&mut rows, &mut fields, &mut field, line);
    }
    let width = rows.first().ok_or_else(malformed)?.1.len();
    if rows.iter().any(|(_, f)| f.len() != width) {
        return Err(malformed());
    }
    Ok(rows)
}

#[cfg(test)]
#[path = "table_tests.rs"]
mod table_tests;
