//! Strict `<workbook>` XML DSL parser and validator.
//!
//! Ported from plexify `packages/docs-engine/src/workbook.ts`.

use std::collections::HashSet;

use crate::ast::{
    Doc, RangeRef, WorkbookCell, WorkbookChart, WorkbookDateSystem, WorkbookFilter, Worksheet,
    limits,
};
use crate::error::{OfficeError, ParseErrorCode};

use super::dom::Element;

const WORKBOOK_ATTRS: &[&str] = &["title", "date-system"];
const WORKSHEET_ATTRS: &[&str] = &[
    "name",
    "widths",
    "freeze-rows",
    "freeze-columns",
    "filter",
    "charts",
];
const ROW_ATTRS: &[&str] = &["height"];
const CELL_ATTRS: &[&str] = &[
    "type",
    "bold",
    "italic",
    "color",
    "background",
    "format",
    "colspan",
    "rowspan",
];

fn grammar(msg: impl Into<String>) -> OfficeError {
    OfficeError::parse(ParseErrorCode::Grammar, msg)
}

fn limit(msg: impl Into<String>) -> OfficeError {
    OfficeError::parse(ParseErrorCode::Limit, msg)
}

fn checked_children<'a>(
    el: &'a Element,
    allowed_attrs: &[&str],
    expected_child: &str,
) -> Result<Vec<&'a Element>, OfficeError> {
    for (k, _) in &el.attrs {
        if !allowed_attrs.contains(&k.as_str()) {
            return Err(grammar(format!("unsupported attribute {}.{}", el.tag, k)));
        }
    }
    if el.has_direct_nonblank_text() {
        return Err(grammar(format!(
            "text must be inside <cell>, not <{}>",
            el.tag
        )));
    }
    let mut out = Vec::new();
    for child in el.element_children() {
        if child.tag != expected_child {
            return Err(grammar(format!(
                "expected <{expected_child}> inside <{}>, got <{}>",
                el.tag, child.tag
            )));
        }
        out.push(child);
    }
    Ok(out)
}

fn number_attr(el: &Element, name: &str) -> Result<Option<f64>, OfficeError> {
    let Some(raw) = el.attr(name) else {
        return Ok(None);
    };
    if raw.trim().is_empty() {
        return Err(grammar(format!("invalid {name}")));
    }
    let v: f64 = raw
        .trim()
        .parse()
        .map_err(|_| grammar(format!("invalid {name}")))?;
    Ok(Some(v))
}

fn usize_attr(
    el: &Element,
    name: &str,
    min: usize,
    max: usize,
) -> Result<Option<usize>, OfficeError> {
    let Some(raw) = el.attr(name) else {
        return Ok(None);
    };
    if raw.trim().is_empty() {
        return Err(grammar(format!("invalid {name}")));
    }
    let v: usize = raw
        .trim()
        .parse()
        .map_err(|_| grammar(format!("invalid {name}: expected {min}..{max} integer")))?;
    if v < min || v > max {
        return Err(grammar(format!(
            "invalid {name}: expected {min}..{max} integer"
        )));
    }
    Ok(Some(v))
}

pub(crate) fn parse_workbook(el: &Element) -> Result<Doc, OfficeError> {
    let title = el.attr("title").map(str::to_string);
    let date_system = match el.attr("date-system") {
        None => None,
        Some("1900") => Some(WorkbookDateSystem::Excel1900),
        Some("1904") => Some(WorkbookDateSystem::Excel1904),
        Some(other) => {
            return Err(grammar(format!(
                "workbook date-system must be 1900 or 1904, got \"{other}\""
            )));
        }
    };

    let sheet_els = checked_children(el, WORKBOOK_ATTRS, "worksheet")?;
    let mut worksheets = Vec::with_capacity(sheet_els.len());

    for sheet_el in sheet_els {
        let row_els = checked_children(sheet_el, WORKSHEET_ATTRS, "row")?;
        let name = sheet_el.attr("name").unwrap_or("").to_string();
        let mut heights: Vec<f64> = Vec::new();
        let mut rows = Vec::with_capacity(row_els.len());

        for (i, row_el) in row_els.iter().enumerate() {
            if let Some(h) = number_attr(row_el, "height")? {
                while heights.len() < i {
                    heights.push(15.0);
                }
                heights.push(h);
            }
            let cell_els = checked_children(row_el, ROW_ATTRS, "cell")?;
            let mut row = Vec::with_capacity(cell_els.len());
            for cell_el in cell_els {
                row.push(parse_cell(cell_el)?);
            }
            rows.push(row);
        }

        let column_widths = match sheet_el.attr("widths") {
            Some(raw) => {
                if raw.trim().is_empty() || raw.split(',').any(|v| v.trim().is_empty()) {
                    return Err(grammar("invalid column widths"));
                }
                let mut widths = Vec::new();
                for part in raw.split(',') {
                    let v: f64 = part
                        .trim()
                        .parse()
                        .map_err(|_| grammar("invalid column widths"))?;
                    widths.push(v);
                }
                Some(widths)
            }
            None => None,
        };

        let freeze_rows = usize_attr(sheet_el, "freeze-rows", 0, limits::WORKBOOK_MAX_ROWS)?;
        let freeze_columns = usize_attr(sheet_el, "freeze-columns", 0, limits::WORKBOOK_MAX_COLS)?;
        let filter = match sheet_el.attr("filter") {
            Some(raw) => Some(
                serde_json::from_str::<WorkbookFilter>(raw)
                    .map_err(|err| grammar(format!("invalid worksheet filter JSON: {err}")))?,
            ),
            None => None,
        };
        let charts = match sheet_el.attr("charts") {
            Some(raw) => Some(
                serde_json::from_str::<Vec<WorkbookChart>>(raw)
                    .map_err(|err| grammar(format!("invalid worksheet charts JSON: {err}")))?,
            ),
            None => None,
        };

        worksheets.push(Worksheet {
            name,
            rows,
            column_widths,
            row_heights: (!heights.is_empty()).then_some(heights),
            freeze_rows,
            freeze_columns,
            filter,
            charts,
        });
    }

    let doc = Doc::Workbook {
        title,
        date_system,
        worksheets,
    };
    validate_workbook(&doc)?;
    Ok(doc)
}

fn parse_cell(el: &Element) -> Result<WorkbookCell, OfficeError> {
    for (k, _) in &el.attrs {
        if !CELL_ATTRS.contains(&k.as_str()) {
            return Err(grammar(format!("unsupported attribute cell.{k}")));
        }
    }
    if el.has_element_children() {
        return Err(grammar(
            "workbook cells contain plain text, not nested markup",
        ));
    }
    let kind = el.attr("type").unwrap_or("string").to_string();
    let value = el.text_content();
    let parse_bool = |key: &str| -> Result<bool, OfficeError> {
        match el.attr(key) {
            None => Ok(false),
            Some("true") => Ok(true),
            Some("false") => Ok(false),
            Some(_) => Err(grammar(format!("{key} must be true or false"))),
        }
    };
    let bold = parse_bool("bold")?;
    let italic = parse_bool("italic")?;
    let color = el.attr("color").map(str::to_string);
    let background = el.attr("background").map(str::to_string);
    let format = el.attr("format").map(str::to_string);
    let colspan = usize_attr(el, "colspan", 1, limits::WORKBOOK_MAX_COLS)?;
    let rowspan = usize_attr(el, "rowspan", 1, limits::WORKBOOK_MAX_ROWS)?;

    Ok(WorkbookCell {
        kind,
        value,
        bold,
        italic,
        color,
        background,
        format,
        colspan,
        rowspan,
    })
}

pub(crate) fn valid_text(s: &str) -> bool {
    s.chars().all(|c| {
        c == '\t' || c == '\n' || c == '\r' || (c >= ' ' && c != '\u{fffe}' && c != '\u{ffff}')
    })
}

fn valid_hex6(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

pub(crate) fn valid_iso_date(s: &str) -> bool {
    let mut parts = s.split('-');
    let (Some(y), Some(m), Some(d), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    if y.len() != 4
        || m.len() != 2
        || d.len() != 2
        || ![y, m, d]
            .iter()
            .all(|v| v.bytes().all(|b| b.is_ascii_digit()))
    {
        return false;
    }
    let (Ok(y), Ok(m), Ok(d)) = (y.parse::<u32>(), m.parse::<u32>(), d.parse::<u32>()) else {
        return false;
    };
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) {
                29
            } else {
                28
            }
        }
        _ => 0,
    };
    y >= 1 && d >= 1 && d <= days
}

pub(crate) fn validate_cell(cell: &WorkbookCell) -> Result<usize, OfficeError> {
    let text_units = cell.value.encode_utf16().count();
    if text_units > limits::WORKBOOK_MAX_CELL_TEXT_UNITS || !valid_text(&cell.value) {
        return Err(grammar("invalid or oversized cell text"));
    }
    if let Some(c) = &cell.color
        && !valid_hex6(c)
    {
        return Err(grammar("color must be #rrggbb"));
    }
    if let Some(bg) = &cell.background
        && !valid_hex6(bg)
    {
        return Err(grammar("background must be #rrggbb"));
    }
    if let Some(fmt) = &cell.format
        && (fmt.is_empty() || fmt.len() > 128 || !valid_text(fmt))
    {
        return Err(grammar("number format must have 1..128 valid characters"));
    }
    if let Some(span) = cell.colspan
        && !(1..=limits::WORKBOOK_MAX_COLS).contains(&span)
    {
        return Err(grammar("invalid colspan"));
    }
    if let Some(span) = cell.rowspan
        && !(1..=limits::WORKBOOK_MAX_ROWS).contains(&span)
    {
        return Err(grammar("invalid rowspan"));
    }

    match cell.kind.as_str() {
        "string" => {}
        "number" => {
            if cell.value.is_empty() || cell.value.trim() != cell.value {
                return Err(grammar("invalid finite numeric cell"));
            }
            let n: f64 = cell
                .value
                .parse()
                .map_err(|_| grammar("invalid finite numeric cell"))?;
            if !n.is_finite() {
                return Err(grammar("invalid finite numeric cell"));
            }
            let mantissa = cell.value.split(['e', 'E']).next().unwrap_or("");
            let significant = mantissa
                .trim_matches(|c: char| matches!(c, '0' | '.' | '+' | '-'))
                .bytes()
                .filter(u8::is_ascii_digit)
                .count();
            if significant > 15 {
                return Err(grammar(
                    "Excel numbers support at most 15 significant digits; use string for identifiers or higher precision",
                ));
            }
            if (significant > 0 && n.abs() < 2.225_073_858_507_201_4e-308)
                || n.abs() > 9.999_999_999_999_99e307
            {
                return Err(grammar(
                    "number is outside the Excel range; use string to retain it",
                ));
            }
        }
        "boolean" => {
            if cell.value != "true" && cell.value != "false" {
                return Err(grammar("boolean cell must be true or false"));
            }
        }
        "date" => {
            if !valid_iso_date(&cell.value) {
                return Err(grammar("date cell must be a valid ISO YYYY-MM-DD"));
            }
        }
        "formula" => {
            if cell.value.trim().is_empty()
                || cell.value.len() > limits::WORKBOOK_MAX_FORMULA_LEN
                || cell.value.contains(['[', ']', '|'])
                || cell.value.contains("://")
            {
                return Err(grammar(
                    "external, DDE, and network formulas are unsupported",
                ));
            }
            let stripped = cell
                .value
                .trim()
                .strip_prefix('=')
                .unwrap_or(cell.value.trim());
            if stripped.trim().is_empty() {
                return Err(grammar("formula must contain an expression"));
            }
            let mut compact = cell.value.to_ascii_uppercase();
            compact.retain(|c| !c.is_whitespace());
            if [
                "HYPERLINK(",
                "WEBSERVICE(",
                "RTD(",
                "DDE(",
                "CALL(",
                "REGISTER(",
                "EXEC(",
                "IMAGE(",
                "FILE:",
                "HTTP:",
                "HTTPS:",
                "FTP:",
            ]
            .iter()
            .any(|banned| compact.contains(banned))
            {
                return Err(grammar(
                    "external, DDE, and network formulas are unsupported",
                ));
            }
        }
        other => {
            return Err(grammar(format!("unsupported cell type '{other}'")));
        }
    }
    Ok(text_units)
}

/// Validate a `Doc::Workbook` against all structural, style, merge, and budget limits.
pub(crate) fn validate_workbook(doc: &Doc) -> Result<(), OfficeError> {
    let Doc::Workbook {
        title, worksheets, ..
    } = doc
    else {
        return Err(grammar("expected workbook AST"));
    };
    if worksheets.is_empty() {
        return Err(grammar("workbook requires 1..32 worksheets"));
    }
    if worksheets.len() > limits::WORKBOOK_MAX_SHEETS {
        return Err(limit("workbook requires 1..32 worksheets"));
    }
    if let Some(t) = title
        && (t.chars().count() > 200 || !valid_text(t))
    {
        return Err(grammar("invalid workbook title"));
    }

    let mut names = HashSet::new();
    let mut styles: HashSet<(bool, bool, &str, &str, &str)> = HashSet::new();
    let mut cell_count = 0usize;
    let mut text_units = 0usize;

    for sheet in worksheets {
        if sheet.name.trim().is_empty()
            || sheet.name.encode_utf16().count() > 31
            || !valid_text(&sheet.name)
            || sheet.name.contains(['\\', '/', '[', ']', ':', '*', '?'])
            || sheet.name.starts_with('\'')
            || sheet.name.ends_with('\'')
            || !names.insert(sheet.name.to_lowercase())
        {
            return Err(grammar(
                "worksheet name must be unique, nonempty, at most 31 UTF-16 units, and contain no Excel reserved characters",
            ));
        }
        if sheet.rows.len() > limits::WORKBOOK_MAX_ROWS {
            return Err(grammar("worksheet exceeds 10000 rows"));
        }
        if let Some(widths) = &sheet.column_widths {
            if widths.len() > limits::WORKBOOK_MAX_COLS
                || widths
                    .iter()
                    .any(|v| !v.is_finite() || *v < 0.01 || *v > 255.0)
            {
                return Err(grammar("invalid column widths"));
            }
        }
        if let Some(heights) = &sheet.row_heights {
            if heights.len() > limits::WORKBOOK_MAX_ROWS
                || heights
                    .iter()
                    .any(|v| !v.is_finite() || *v < 0.01 || *v > 409.0)
            {
                return Err(grammar("invalid row heights"));
            }
        }
        let width = sheet
            .rows
            .iter()
            .map(Vec::len)
            .max()
            .unwrap_or(0)
            .max(sheet.column_widths.as_ref().map_or(0, Vec::len));
        let height = sheet
            .rows
            .len()
            .max(sheet.row_heights.as_ref().map_or(0, Vec::len));
        if width > limits::WORKBOOK_MAX_COLS || height > limits::WORKBOOK_MAX_ROWS {
            return Err(grammar("worksheet dimension limit exceeded"));
        }
        if sheet.freeze_rows.unwrap_or(0) > height || sheet.freeze_columns.unwrap_or(0) > width {
            return Err(grammar("invalid freeze panes"));
        }
        validate_worksheet_objects(sheet)?;

        let mut covered = HashSet::new();
        for (r, row) in sheet.rows.iter().enumerate() {
            if row.len() > limits::WORKBOOK_MAX_COLS {
                return Err(grammar("row exceeds 256 columns"));
            }
            cell_count += row.len();
            if cell_count > limits::WORKBOOK_MAX_CELLS {
                return Err(limit("workbook exceeds 100000 cells"));
            }
            for (c, cell) in row.iter().enumerate() {
                text_units += validate_cell(cell)?;
                if text_units > limits::WORKBOOK_MAX_TOTAL_TEXT_UNITS {
                    return Err(limit("workbook exceeds 4 Mi UTF-16 units of cell text"));
                }
                let style_key = (
                    cell.bold,
                    cell.italic,
                    cell.color.as_deref().unwrap_or(""),
                    cell.background.as_deref().unwrap_or(""),
                    cell.format.as_deref().unwrap_or(if cell.kind == "date" {
                        "yyyy-mm-dd"
                    } else {
                        "General"
                    }),
                );
                styles.insert(style_key);
                if styles.len() > limits::WORKBOOK_MAX_STYLES {
                    return Err(limit("workbook exceeds 1024 distinct styles"));
                }

                let colspan = cell.colspan.unwrap_or(1);
                let rowspan = cell.rowspan.unwrap_or(1);
                if covered.contains(&(r, c))
                    && (!cell.value.is_empty() || colspan > 1 || rowspan > 1)
                {
                    return Err(grammar("merged cells overlap or hide nonempty cells"));
                }
                if colspan == 1 && rowspan == 1 {
                    continue;
                }
                if r + rowspan > height || c + colspan > width {
                    return Err(grammar("merge is outside worksheet dimensions"));
                }
                for y in r..r + rowspan {
                    for x in c..c + colspan {
                        if !covered.insert((y, x)) {
                            return Err(grammar("merged cells overlap"));
                        }
                        if (y != r || x != c)
                            && sheet.rows.get(y).and_then(|row| row.get(x)).is_some_and(
                                |covered_cell| {
                                    !covered_cell.value.is_empty()
                                        || covered_cell.colspan.unwrap_or(1) > 1
                                        || covered_cell.rowspan.unwrap_or(1) > 1
                                },
                            )
                        {
                            return Err(grammar("merge would hide nonempty cells"));
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

/// Parse a local A1 range like `A1:C10` or `$B$2` into 0-based `(r1, c1, r2, c2)`.
pub(crate) fn parse_range(value: &str) -> Result<(usize, usize, usize, usize), OfficeError> {
    let mut parts = value.split(':');
    let first = parts
        .next()
        .ok_or_else(|| grammar("invalid workbook range"))?;
    let second = parts.next();
    if parts.next().is_some() {
        return Err(grammar("invalid workbook range"));
    }
    let (r1, c1) = parse_cell_ref(first)?;
    let (r2, c2) = match second {
        Some(p) => parse_cell_ref(p)?,
        None => (r1, c1),
    };
    if r2 < r1 || c2 < c1 {
        return Err(grammar("invalid workbook range order"));
    }
    Ok((r1, c1, r2, c2))
}

fn parse_cell_ref(point: &str) -> Result<(usize, usize), OfficeError> {
    let s = point.strip_prefix('$').unwrap_or(point);
    let col_len = s.bytes().take_while(u8::is_ascii_uppercase).count();
    if !(1..=2).contains(&col_len) {
        return Err(grammar("invalid workbook range"));
    }
    let col_str = &s[..col_len];
    let rest = &s[col_len..];
    let row_str = rest.strip_prefix('$').unwrap_or(rest);
    if row_str.is_empty()
        || row_str.len() > 5
        || row_str.starts_with('0')
        || !row_str.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(grammar("invalid workbook range"));
    }
    let mut col = 0usize;
    for b in col_str.bytes() {
        col = col * 26 + usize::from(b - b'A' + 1);
    }
    let row: usize = row_str
        .parse()
        .map_err(|_| grammar("invalid workbook range"))?;
    if !(1..=limits::WORKBOOK_MAX_ROWS).contains(&row)
        || !(1..=limits::WORKBOOK_MAX_COLS).contains(&col)
    {
        return Err(grammar("workbook range out of bounds"));
    }
    Ok((row - 1, col - 1))
}

fn validate_source_range(r: &RangeRef) -> Result<Option<usize>, OfficeError> {
    if r.sheet.len() > 31 || !valid_text(&r.sheet) {
        return Err(grammar("invalid chart source sheet"));
    }
    if r.sheet == "#REF!" || r.range == "#REF!" {
        return Ok(None);
    }
    if r.sheet.trim().is_empty() {
        return Err(grammar("missing chart source sheet"));
    }
    let (r1, c1, r2, c2) = parse_range(&r.range)?;
    if r1 != r2 && c1 != c2 {
        return Err(grammar("chart series must be one-dimensional"));
    }
    Ok(Some((r2 - r1).max(c2 - c1) + 1))
}

fn validate_worksheet_objects(sheet: &Worksheet) -> Result<(), OfficeError> {
    if let Some(filter) = &sheet.filter {
        let (_, c1, _, c2) = parse_range(&filter.range)?;
        if filter.columns.len() > c2 - c1 + 1 {
            return Err(grammar("invalid filter columns"));
        }
        let mut seen = HashSet::new();
        for col in &filter.columns {
            if col.column > c2 - c1 || !seen.insert(col.column) {
                return Err(grammar("invalid or duplicate filter column"));
            }
            if col.values.is_some() == col.condition.is_some() {
                return Err(grammar("filter requires exactly one criterion"));
            }
            if let Some(vals) = &col.values
                && vals.len() > 1000
            {
                return Err(grammar("invalid filter values"));
            }
            if let Some(cond) = &col.condition {
                if !matches!(
                    cond.op.as_str(),
                    "eq" | "ne"
                        | "lt"
                        | "lte"
                        | "gt"
                        | "gte"
                        | "contains"
                        | "notContains"
                        | "beginsWith"
                        | "endsWith"
                        | "blank"
                        | "notBlank"
                ) {
                    return Err(grammar("invalid filter operation"));
                }
                if !matches!(cond.op.as_str(), "blank" | "notBlank") && cond.value.is_none() {
                    return Err(grammar("missing filter value"));
                }
            }
        }
    }
    if let Some(charts) = &sheet.charts {
        if charts.len() > 32 {
            return Err(grammar("invalid worksheet charts"));
        }
        let mut ids = HashSet::new();
        for chart in charts {
            if chart.id.is_empty()
                || chart.id.len() > 128
                || !valid_text(&chart.id)
                || !ids.insert(chart.id.as_str())
                || !matches!(
                    chart.kind.as_str(),
                    "bar" | "line" | "pie" | "doughnut" | "area"
                )
            {
                return Err(grammar("invalid chart identity or kind"));
            }
            if let Some(title) = &chart.title
                && (title.len() > 200 || !valid_text(title))
            {
                return Err(grammar("invalid chart title"));
            }
            if chart.series.is_empty() || chart.series.len() > 32 {
                return Err(grammar("invalid chart series"));
            }
            for s in &chart.series {
                if let Some(name) = &s.name
                    && (name.len() > 200 || !valid_text(name))
                {
                    return Err(grammar("invalid chart series name"));
                }
                let values_len = validate_source_range(&s.values)?;
                if let Some(cats) = &s.categories {
                    let cats_len = validate_source_range(cats)?;
                    if let (Some(vl), Some(cl)) = (values_len, cats_len)
                        && vl != cl
                    {
                        return Err(grammar("chart category/value lengths differ"));
                    }
                }
            }
            if chart.anchor.row > 9999
                || chart.anchor.col > 255
                || !chart.anchor.width.is_finite()
                || !(1.0..=4096.0).contains(&chart.anchor.width)
                || !chart.anchor.height.is_finite()
                || !(1.0..=4096.0).contains(&chart.anchor.height)
            {
                return Err(grammar("invalid chart anchor"));
            }
        }
    }
    Ok(())
}
