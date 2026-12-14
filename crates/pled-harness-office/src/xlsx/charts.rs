//! AutoFilter and native DrawingML chart XML parts for XLSX worksheets.
//!
//! Ported from plexify `apps/converter/src/xlsx_charts.rs`, reading literal cell
//! values directly from `Worksheet` without vendoring ironcalc.

use std::fmt::Write as _;
use std::io::Cursor;

use zip::ZipWriter;

use crate::ast::{RangeRef, WorkbookChart, WorkbookFilter, Worksheet};
use crate::dsl::workbook::parse_range;
use crate::error::OfficeError;

use super::{part, xml};

const REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const OFFICE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const CHART: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const DRAW: &str = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";

pub(crate) fn filter(out: &mut String, filter: &WorkbookFilter) -> Result<(), OfficeError> {
    let range = xml(&filter.range);
    let _ = write!(out, "<autoFilter ref=\"{range}\">");
    for column in &filter.columns {
        let _ = write!(out, "<filterColumn colId=\"{}\">", column.column);
        if let Some(values) = &column.values {
            let blank = usize::from(values.iter().any(serde_json::Value::is_null));
            let _ = write!(out, "<filters blank=\"{blank}\">");
            for value in values {
                if value.is_null() {
                    continue;
                }
                let raw = match value {
                    serde_json::Value::String(s) => s.clone(),
                    serde_json::Value::Bool(b) => {
                        if *b {
                            "1".into()
                        } else {
                            "0".into()
                        }
                    }
                    v => v.to_string(),
                };
                let escaped = xml(&raw);
                let _ = write!(out, "<filter val=\"{escaped}\"/>");
            }
            out.push_str("</filters>");
        } else if let Some(condition) = &column.condition {
            let mut value = condition
                .value
                .as_ref()
                .map(|v| match v {
                    serde_json::Value::Null => String::new(),
                    serde_json::Value::Bool(b) => {
                        if *b {
                            "1".into()
                        } else {
                            "0".into()
                        }
                    }
                    serde_json::Value::String(s) => s.clone(),
                    v => v.to_string(),
                })
                .unwrap_or_default();
            let operator = match condition.op.as_str() {
                "eq" | "contains" | "beginsWith" | "endsWith" | "blank" => "equal",
                "ne" | "notContains" | "notBlank" => "notEqual",
                "lt" => "lessThan",
                "lte" => "lessThanOrEqual",
                "gt" => "greaterThan",
                "gte" => "greaterThanOrEqual",
                _ => {
                    return Err(OfficeError::Validation(
                        "unsupported filter operation".into(),
                    ));
                }
            };
            if matches!(
                condition.op.as_str(),
                "contains" | "notContains" | "beginsWith" | "endsWith"
            ) {
                value = value
                    .replace('~', "~~")
                    .replace('*', "~*")
                    .replace('?', "~?");
                value = match condition.op.as_str() {
                    "contains" | "notContains" => format!("*{value}*"),
                    "beginsWith" => format!("{value}*"),
                    _ => format!("*{value}"),
                };
            }
            if matches!(condition.op.as_str(), "blank" | "notBlank") {
                value.clear();
            }
            let escaped = xml(&value);
            let _ = write!(
                out,
                "<customFilters><customFilter operator=\"{operator}\" val=\"{escaped}\"/></customFilters>"
            );
        }
        out.push_str("</filterColumn>");
    }
    out.push_str("</autoFilter>");
    Ok(())
}

fn formula(reference: &RangeRef) -> String {
    if reference.sheet == "#REF!" || reference.range == "#REF!" {
        "#REF!".into()
    } else {
        format!(
            "'{}'!{}",
            reference.sheet.replace('\'', "''"),
            reference.range
        )
    }
}

fn literal_values(
    reference: &RangeRef,
    worksheets: &[Worksheet],
) -> Result<Vec<Option<String>>, OfficeError> {
    if reference.sheet == "#REF!" || reference.range == "#REF!" {
        return Ok(Vec::new());
    }
    let Some(sheet) = worksheets
        .iter()
        .find(|s| s.name.eq_ignore_ascii_case(&reference.sheet))
    else {
        return Ok(Vec::new());
    };
    let (r, c, y, x) = parse_range(&reference.range)?;
    if r != y && c != x {
        return Err(OfficeError::Validation(
            "chart series must be one-dimensional".into(),
        ));
    }
    let mut values = Vec::new();
    for row in r..=y {
        for col in c..=x {
            let cell = sheet.rows.get(row).and_then(|r| r.get(col));
            let val = match cell {
                Some(cell) if cell.kind != "formula" && !cell.value.is_empty() => {
                    Some(cell.value.clone())
                }
                _ => None,
            };
            values.push(val);
        }
    }
    Ok(values)
}

fn cache(out: &mut String, values: &[Option<String>], numeric: bool) {
    let kind = if numeric { "num" } else { "str" };
    let _ = write!(out, "<c:{kind}Cache>");
    if numeric {
        out.push_str("<c:formatCode>General</c:formatCode>");
    }
    let _ = write!(out, "<c:ptCount val=\"{}\"/>", values.len());
    for (i, value) in values.iter().enumerate() {
        let Some(value) = value else {
            continue;
        };
        if numeric && value.parse::<f64>().is_err() {
            continue;
        }
        let escaped = xml(value);
        let _ = write!(out, "<c:pt idx=\"{i}\"><c:v>{escaped}</c:v></c:pt>");
    }
    let _ = write!(out, "</c:{kind}Cache>");
}

fn chart_xml(chart: &WorkbookChart, worksheets: &[Worksheet]) -> Result<String, OfficeError> {
    let mut out = format!(
        "<c:chartSpace xmlns:c=\"{CHART}\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><c:chart>"
    );
    if let Some(title) = &chart.title {
        let escaped = xml(title);
        let _ = write!(
            out,
            "<c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t>{escaped}</a:t></a:r></a:p></c:rich></c:tx></c:title>"
        );
    }
    let _ = write!(out, "<c:plotArea><c:layout/><c:{}Chart>", chart.kind);
    if chart.kind == "bar" {
        out.push_str("<c:barDir val=\"col\"/><c:grouping val=\"clustered\"/>");
    } else if matches!(chart.kind.as_str(), "line" | "area") {
        out.push_str("<c:grouping val=\"standard\"/>");
    }
    for (i, series) in chart.series.iter().enumerate() {
        let _ = write!(out, "<c:ser><c:idx val=\"{i}\"/><c:order val=\"{i}\"/>");
        if let Some(name) = &series.name {
            let escaped = xml(name);
            let _ = write!(out, "<c:tx><c:v>{escaped}</c:v></c:tx>");
        }
        let values = literal_values(&series.values, worksheets)?;
        out.push_str("<c:cat>");
        if let Some(categories) = &series.categories {
            let cf = formula(categories);
            let f = xml(&cf);
            let _ = write!(out, "<c:strRef><c:f>{f}</c:f>");
            cache(&mut out, &literal_values(categories, worksheets)?, false);
            out.push_str("</c:strRef>");
        } else {
            let _ = write!(out, "<c:strLit><c:ptCount val=\"{}\"/>", values.len());
            for index in 0..values.len() {
                let _ = write!(out, "<c:pt idx=\"{index}\"><c:v>{}</c:v></c:pt>", index + 1);
            }
            out.push_str("</c:strLit>");
        }
        let vf_raw = formula(&series.values);
        let vf = xml(&vf_raw);
        let _ = write!(out, "</c:cat><c:val><c:numRef><c:f>{vf}</c:f>");
        cache(&mut out, &values, true);
        out.push_str("</c:numRef></c:val></c:ser>");
    }
    let axes = matches!(chart.kind.as_str(), "bar" | "line" | "area");
    if chart.kind == "doughnut" {
        out.push_str("<c:holeSize val=\"50\"/>");
    }
    if axes {
        out.push_str("<c:axId val=\"1\"/><c:axId val=\"2\"/>");
    }
    let _ = write!(out, "</c:{}Chart>", chart.kind);
    if axes {
        out.push_str(
            "<c:catAx><c:axId val=\"1\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"b\"/><c:tickLblPos val=\"nextTo\"/><c:crossAx val=\"2\"/><c:crosses val=\"autoZero\"/></c:catAx><c:valAx><c:axId val=\"2\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"l\"/><c:numFmt formatCode=\"General\" sourceLinked=\"1\"/><c:tickLblPos val=\"nextTo\"/><c:crossAx val=\"1\"/><c:crosses val=\"autoZero\"/><c:crossBetween val=\"between\"/></c:valAx>",
        );
    }
    out.push_str(
        "</c:plotArea><c:legend><c:legendPos val=\"r\"/></c:legend><c:plotVisOnly val=\"1\"/></c:chart></c:chartSpace>",
    );
    Ok(out)
}

pub(crate) fn write_parts(
    zip: &mut ZipWriter<Cursor<Vec<u8>>>,
    content: &mut String,
    sheet_id: usize,
    next_id: &mut usize,
    charts: &[WorkbookChart],
    worksheets: &[Worksheet],
) -> Result<(), OfficeError> {
    let mut drawing = format!(
        "<xdr:wsDr xmlns:xdr=\"{DRAW}\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"{OFFICE}\">"
    );
    let mut rels = format!("<Relationships xmlns=\"{REL}\">");
    for chart in charts {
        *next_id += 1;
        let id = *next_id;
        let anchor = &chart.anchor;
        let cx = (anchor.width * 9525.0).round() as u64;
        let cy = (anchor.height * 9525.0).round() as u64;
        let chart_name = xml(&chart.id);
        let _ = write!(
            drawing,
            "<xdr:oneCellAnchor><xdr:from><xdr:col>{}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:ext cx=\"{cx}\" cy=\"{cy}\"/><xdr:graphicFrame macro=\"\"><xdr:nvGraphicFramePr><xdr:cNvPr id=\"{id}\" name=\"{chart_name}\"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></xdr:xfrm><a:graphic><a:graphicData uri=\"{CHART}\"><c:chart xmlns:c=\"{CHART}\" r:id=\"chart{id}\"/></a:graphicData></a:graphic></xdr:graphicFrame><xdr:clientData/></xdr:oneCellAnchor>",
            anchor.col, anchor.row
        );
        let _ = write!(
            rels,
            "<Relationship Id=\"chart{id}\" Type=\"{OFFICE}/chart\" Target=\"../charts/chart{id}.xml\"/>"
        );
        let _ = write!(
            content,
            "<Override PartName=\"/xl/charts/chart{id}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.drawingml.chart+xml\"/>"
        );
        part(
            zip,
            &format!("xl/charts/chart{id}.xml"),
            &chart_xml(chart, worksheets)?,
        )?;
    }
    drawing.push_str("</xdr:wsDr>");
    rels.push_str("</Relationships>");
    let _ = write!(
        content,
        "<Override PartName=\"/xl/drawings/drawing{sheet_id}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.drawingml.drawing+xml\"/>"
    );
    part(zip, &format!("xl/drawings/drawing{sheet_id}.xml"), &drawing)?;
    part(
        zip,
        &format!("xl/drawings/_rels/drawing{sheet_id}.xml.rels"),
        &rels,
    )?;
    part(
        zip,
        &format!("xl/worksheets/_rels/sheet{sheet_id}.xml.rels"),
        &format!(
            "<Relationships xmlns=\"{REL}\"><Relationship Id=\"drawing\" Type=\"{OFFICE}/drawing\" Target=\"../drawings/drawing{sheet_id}.xml\"/></Relationships>"
        ),
    )?;
    Ok(())
}
