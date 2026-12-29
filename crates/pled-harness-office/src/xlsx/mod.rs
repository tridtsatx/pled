//! OOXML `.xlsx` workbook writer.
//!
//! Writes typed cells (`string` as `inlineStr`, `number`, `boolean`, ISO `date`,
//! explicit `formula` with pure-Rust cached `<v>` results), cell styles, merges,
//! column widths, row heights, frozen panes, `1900`/`1904` date systems, filters,
//! and native worksheet charts.
//!
//! ## Formula recalculation
//!
//! Formulas are evaluated by [`formula::evaluate_workbook`] and written with
//! cached `<v>` results (and `t="str"` / `t="b"` / `t="e"` when non-numeric)
//! alongside `<f>`. The workbook also emits
//! `<calcPr calcId="0" fullCalcOnLoad="1" forceFullCalc="1"/>` so Excel and
//! LibreOffice recalculate formulas whenever the user edits the workbook.
//!
//! Ported from plexify `apps/converter/src/xlsx.rs`.

mod charts;
pub mod formula;

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{Cursor, Write};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipWriter};

use crate::ast::{Doc, WorkbookCell, WorkbookDateSystem};
use crate::dsl::workbook::validate_workbook;
use crate::error::OfficeError;

use self::formula::{FormulaValue, evaluate_workbook};

const NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

pub(crate) fn xml(s: &str) -> Cow<'_, str> {
    if !s.contains(['&', '<', '>', '"', '\r'].as_slice()) {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\r' => out.push_str("&#13;"),
            _ => out.push(c),
        }
    }
    Cow::Owned(out)
}

fn spreadsheet_text(s: &str) -> Cow<'_, str> {
    let bytes = s.as_bytes();
    let mut output: Option<String> = None;
    let mut start = 0;
    let mut i = 0;
    while i + 7 <= bytes.len() {
        if bytes[i] == b'_'
            && matches!(bytes[i + 1], b'x' | b'X')
            && bytes[i + 2..i + 6].iter().all(u8::is_ascii_hexdigit)
            && bytes[i + 6] == b'_'
        {
            let out = output.get_or_insert_with(|| String::with_capacity(s.len() + 6));
            out.push_str(&s[start..i]);
            out.push_str("_x005F_");
            out.push_str(&s[i + 1..i + 7]);
            i += 7;
            start = i;
        } else {
            i += 1;
        }
    }
    match output {
        Some(mut out) => {
            out.push_str(&s[start..]);
            Cow::Owned(out)
        }
        None => Cow::Borrowed(s),
    }
}

fn column(out: &mut String, n: usize) {
    if n >= 26 {
        out.push((b'A' + (n / 26 - 1) as u8) as char);
    }
    out.push((b'A' + (n % 26) as u8) as char);
}

pub(crate) fn part(
    zip: &mut ZipWriter<Cursor<Vec<u8>>>,
    name: &str,
    content: &str,
) -> Result<(), OfficeError> {
    let opts = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(DateTime::default());
    zip.start_file(name, opts)
        .map_err(|e| OfficeError::Render(format!("xlsx zip start_file failed: {e}")))?;
    zip.write_all(content.as_bytes())?;
    Ok(())
}

/// Render a `Doc::Workbook` AST to deterministic `.xlsx` bytes.
pub fn render(doc: &Doc) -> Result<Vec<u8>, OfficeError> {
    let Doc::Workbook {
        worksheets,
        date_system,
        ..
    } = doc
    else {
        return Err(OfficeError::IncompatibleFormat {
            root: doc.root_name(),
            format: "xlsx",
            expected: match doc {
                Doc::Document { .. } => "docx",
                Doc::Presentation { .. } => "pptx",
                Doc::Workbook { .. } => "xlsx",
            },
        });
    };

    validate_workbook(doc)?;
    let formula_cache = evaluate_workbook(worksheets, *date_system);

    let mut style_ids: HashMap<StyleKey<'_>, usize> = HashMap::new();
    let mut styles: Vec<StyleKey<'_>> = Vec::new();
    for sheet in worksheets {
        for row in &sheet.rows {
            for c in row {
                let key = style_key(c);
                if let std::collections::hash_map::Entry::Vacant(entry) = style_ids.entry(key) {
                    entry.insert(styles.len());
                    styles.push(key);
                }
            }
        }
    }

    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let mut content = String::from(
        "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
         <Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>\
         <Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>",
    );
    let mut wb = format!(
        "<workbook xmlns=\"{NS}\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">"
    );
    if *date_system == Some(WorkbookDateSystem::Excel1904) {
        wb.push_str("<workbookPr date1904=\"1\"/>");
    }
    wb.push_str("<sheets>");
    let mut rels = String::from(
        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
         <Relationship Id=\"styles\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>",
    );

    let mut chart_id = 0usize;
    for (i, sheet) in worksheets.iter().enumerate() {
        let id = i + 1;
        let _ = write!(
            content,
            "<Override PartName=\"/xl/worksheets/sheet{id}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>"
        );
        let sheet_name = xml(&sheet.name);
        let _ = write!(
            wb,
            "<sheet name=\"{sheet_name}\" sheetId=\"{id}\" r:id=\"s{id}\"/>"
        );
        let _ = write!(
            rels,
            "<Relationship Id=\"s{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{id}.xml\"/>"
        );

        let mut data = format!(
            "<worksheet xmlns=\"{NS}\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">"
        );
        let freeze_rows = sheet.freeze_rows.unwrap_or(0);
        let freeze_columns = sheet.freeze_columns.unwrap_or(0);
        if freeze_rows > 0 || freeze_columns > 0 {
            let _ = write!(
                data,
                "<sheetViews><sheetView workbookViewId=\"0\"><pane state=\"frozen\" xSplit=\"{freeze_columns}\" ySplit=\"{freeze_rows}\" topLeftCell=\""
            );
            column(&mut data, freeze_columns);
            let active_pane = if freeze_rows > 0 && freeze_columns > 0 {
                "bottomRight"
            } else if freeze_rows > 0 {
                "bottomLeft"
            } else {
                "topRight"
            };
            let _ = write!(
                data,
                "{}\" activePane=\"{active_pane}\"/></sheetView></sheetViews>",
                freeze_rows + 1
            );
        }

        if let Some(widths) = &sheet.column_widths
            && !widths.is_empty()
        {
            data.push_str("<cols>");
            for (col, width) in widths.iter().enumerate() {
                let col_num = col + 1;
                let _ = write!(
                    data,
                    "<col min=\"{col_num}\" max=\"{col_num}\" width=\"{width}\" customWidth=\"1\"/>"
                );
            }
            data.push_str("</cols>");
        }

        data.push_str("<sheetData>");
        let height = sheet
            .rows
            .len()
            .max(sheet.row_heights.as_ref().map_or(0, Vec::len));
        for r in 0..height {
            let row_num = r + 1;
            let _ = write!(data, "<row r=\"{row_num}\"");
            if let Some(h) = sheet.row_heights.as_ref().and_then(|v| v.get(r)) {
                let _ = write!(data, " ht=\"{h}\" customHeight=\"1\"");
            }
            data.push('>');

            if let Some(row) = sheet.rows.get(r) {
                for (col, c) in row.iter().enumerate() {
                    let style = style_ids.get(&style_key(c)).copied().unwrap_or(0);
                    data.push_str("<c r=\"");
                    column(&mut data, col);
                    match c.kind.as_str() {
                        "string" if c.value.is_empty() => {
                            let _ = write!(data, "{row_num}\" s=\"{style}\"/>");
                        }
                        "string" => {
                            let text = spreadsheet_text(&c.value);
                            let escaped = xml(&text);
                            let _ = write!(
                                data,
                                "{row_num}\" s=\"{style}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{escaped}</t></is></c>"
                            );
                        }
                        "formula" => {
                            let raw = c.value.trim();
                            let expr = raw.strip_prefix('=').unwrap_or(raw).trim();
                            let escaped = xml(expr);
                            let cached = formula_cache.get(&(i, r, col));
                            match cached {
                                Some(FormulaValue::Number(n)) => {
                                    let val = FormulaValue::format_number(*n);
                                    let _ = write!(
                                        data,
                                        "{row_num}\" s=\"{style}\"><f>{escaped}</f><v>{val}</v></c>"
                                    );
                                }
                                Some(FormulaValue::Text(text)) => {
                                    let val = xml(text);
                                    let _ = write!(
                                        data,
                                        "{row_num}\" s=\"{style}\" t=\"str\"><f>{escaped}</f><v>{val}</v></c>"
                                    );
                                }
                                Some(FormulaValue::Bool(b)) => {
                                    let val = if *b { "1" } else { "0" };
                                    let _ = write!(
                                        data,
                                        "{row_num}\" s=\"{style}\" t=\"b\"><f>{escaped}</f><v>{val}</v></c>"
                                    );
                                }
                                Some(FormulaValue::Error(err)) => {
                                    let _ = write!(
                                        data,
                                        "{row_num}\" s=\"{style}\" t=\"e\"><f>{escaped}</f><v>{}</v></c>",
                                        err.as_str()
                                    );
                                }
                                Some(FormulaValue::Empty) => {
                                    let _ = write!(
                                        data,
                                        "{row_num}\" s=\"{style}\"><f>{escaped}</f><v>0</v></c>"
                                    );
                                }
                                None => {
                                    let _ = write!(
                                        data,
                                        "{row_num}\" s=\"{style}\"><f>{escaped}</f></c>"
                                    );
                                }
                            }
                        }
                        "boolean" => {
                            let val = if c.value == "true" { "1" } else { "0" };
                            let _ =
                                write!(data, "{row_num}\" s=\"{style}\" t=\"b\"><v>{val}</v></c>");
                        }
                        "date" => {
                            let escaped = xml(&c.value);
                            let _ = write!(
                                data,
                                "{row_num}\" s=\"{style}\" t=\"d\"><v>{escaped}</v></c>"
                            );
                        }
                        _ => {
                            let escaped = xml(&c.value);
                            let _ = write!(
                                data,
                                "{row_num}\" s=\"{style}\" t=\"n\"><v>{escaped}</v></c>"
                            );
                        }
                    }
                }
            }
            data.push_str("</row>");
        }
        data.push_str("</sheetData>");

        if let Some(filter) = &sheet.filter {
            charts::filter(&mut data, filter)?;
        }

        let merges = sheet
            .rows
            .iter()
            .flatten()
            .filter(|c| c.colspan.unwrap_or(1) > 1 || c.rowspan.unwrap_or(1) > 1)
            .count();
        if merges > 0 {
            let _ = write!(data, "<mergeCells count=\"{merges}\">");
            for (r, row) in sheet.rows.iter().enumerate() {
                for (col, cell) in row.iter().enumerate() {
                    let cs = cell.colspan.unwrap_or(1);
                    let rs = cell.rowspan.unwrap_or(1);
                    if cs == 1 && rs == 1 {
                        continue;
                    }
                    data.push_str("<mergeCell ref=\"");
                    column(&mut data, col);
                    let _ = write!(data, "{}:", r + 1);
                    column(&mut data, col + cs - 1);
                    let _ = write!(data, "{}\"/>", r + rs);
                }
            }
            data.push_str("</mergeCells>");
        }

        if let Some(worksheet_charts) = &sheet.charts
            && !worksheet_charts.is_empty()
        {
            charts::write_parts(
                &mut zip,
                &mut content,
                id,
                &mut chart_id,
                worksheet_charts,
                worksheets,
            )?;
            data.push_str("<drawing r:id=\"drawing\"/>");
        }

        data.push_str("</worksheet>");
        part(&mut zip, &format!("xl/worksheets/sheet{id}.xml"), &data)?;
    }

    content.push_str("</Types>");
    wb.push_str(
        "</sheets><calcPr calcId=\"0\" fullCalcOnLoad=\"1\" forceFullCalc=\"1\"/></workbook>",
    );
    rels.push_str("</Relationships>");

    part(&mut zip, "[Content_Types].xml", &content)?;
    part(
        &mut zip,
        "_rels/.rels",
        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"workbook\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>",
    )?;
    part(&mut zip, "xl/workbook.xml", &wb)?;
    part(&mut zip, "xl/_rels/workbook.xml.rels", &rels)?;
    part(&mut zip, "xl/styles.xml", &style_xml(&styles))?;

    zip.finish()
        .map(|c| c.into_inner())
        .map_err(|e| OfficeError::Render(format!("xlsx zip finish failed: {e}")))
}

type StyleKey<'a> = (bool, bool, &'a str, &'a str, &'a str);

fn style_key(c: &WorkbookCell) -> StyleKey<'_> {
    (
        c.bold,
        c.italic,
        c.color.as_deref().unwrap_or(""),
        c.background.as_deref().unwrap_or(""),
        c.format.as_deref().unwrap_or(if c.kind == "date" {
            "yyyy-mm-dd"
        } else {
            "General"
        }),
    )
}

fn style_xml(styles: &[StyleKey<'_>]) -> String {
    let n = styles.len().max(1);
    let mut formats = String::new();
    let mut fonts = String::new();
    let mut fills = String::from(
        "<fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill>",
    );
    let mut xfs = String::new();
    let default = (false, false, "", "", "General");

    for i in 0..n {
        let (bold, italic, color, bg, fmt) = styles.get(i).unwrap_or(&default);
        let fmt_escaped = xml(fmt);
        let num_fmt_id = 164 + i;
        let _ = write!(
            formats,
            "<numFmt numFmtId=\"{num_fmt_id}\" formatCode=\"{fmt_escaped}\"/>"
        );
        fonts.push_str("<font><sz val=\"11\"/><name val=\"Calibri\"/>");
        if *bold {
            fonts.push_str("<b/>");
        }
        if *italic {
            fonts.push_str("<i/>");
        }
        if color.len() == 7 {
            let _ = write!(fonts, "<color rgb=\"FF{}\"/>", &color[1..]);
        }
        fonts.push_str("</font>");
        if bg.len() == 7 {
            let _ = write!(
                fills,
                "<fill><patternFill patternType=\"solid\"><fgColor rgb=\"FF{}\"/><bgColor indexed=\"64\"/></patternFill></fill>",
                &bg[1..]
            );
        } else {
            fills.push_str("<fill><patternFill patternType=\"none\"/></fill>");
        }
        let fill_id = i + 2;
        let _ = write!(
            xfs,
            "<xf numFmtId=\"{num_fmt_id}\" fontId=\"{i}\" fillId=\"{fill_id}\" borderId=\"0\" xfId=\"0\" applyNumberFormat=\"1\" applyFont=\"1\" applyFill=\"1\"/>"
        );
    }

    let fill_count = n + 2;
    format!(
        "<styleSheet xmlns=\"{NS}\">\
         <numFmts count=\"{n}\">{formats}</numFmts>\
         <fonts count=\"{n}\">{fonts}</fonts>\
         <fills count=\"{fill_count}\">{fills}</fills>\
         <borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/></border></borders>\
         <cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs>\
         <cellXfs count=\"{n}\">{xfs}</cellXfs>\
         <cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles>\
         </styleSheet>"
    )
}

#[cfg(test)]
#[path = "xlsx_tests.rs"]
mod xlsx_tests;
