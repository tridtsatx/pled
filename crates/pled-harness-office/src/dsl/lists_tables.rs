//! List, table, and chart DSL parsing split from `dsl/blocks.rs`.

use crate::ast::{Block, ChartSeries, Run, limits};
use crate::error::{OfficeError, ParseDiagnosticCode, ParseErrorCode};

use super::blocks::is_nested_list_tag;
use super::document::{parse_runs, parse_runs_inner};
use super::dom::Element;
use super::{Counters, check_text};

pub(crate) fn parse_bullets(el: &Element, counters: &mut Counters) -> Result<Block, OfficeError> {
    parse_list_like(el, counters, 0, false)
}

pub(crate) fn parse_list_like(
    el: &Element,
    counters: &mut Counters,
    depth: usize,
    strict: bool,
) -> Result<Block, OfficeError> {
    if depth >= limits::MAX_LIST_DEPTH {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            format!(
                "list nesting exceeds maximum depth ({} levels)",
                limits::MAX_LIST_DEPTH
            ),
        ));
    }
    let kind = el.attr("type").filter(|k| !k.is_empty());
    if let Some(k) = kind
        && !matches!(k, "bullet" | "number")
    {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            format!("<{} type=\"{k}\"> must be 'bullet' or 'number'", el.tag),
        ));
    }

    let mut items: Vec<Vec<Run>> = Vec::new();
    let mut sublists: Vec<Option<Box<Block>>> = Vec::new();
    let mut nested = false;

    for child in el.element_children() {
        if child.tag == "item" {
            let (runs, sub) = parse_list_item(child, counters, depth)?;
            items.push(runs);
            if sub.is_some() {
                nested = true;
            }
            sublists.push(sub.map(Box::new));
            continue;
        }
        if is_nested_list_tag(&child.tag) {
            if items.is_empty() {
                if strict {
                    return Err(OfficeError::parse(
                        ParseErrorCode::Grammar,
                        format!("expected <item> inside <list>, got <{}>", child.tag),
                    ));
                }
                counters.warn(
                    format!("<{}> without preceding <item> was ignored", child.tag),
                    ParseDiagnosticCode::ContentDropped,
                );
                continue;
            }
            let last = items.len() - 1;
            let parsed_sub = parse_sublist(child, counters, depth)?;
            let prev = sublists[last].take().map(|b| *b);
            sublists[last] = Some(Box::new(merge_sublists(prev, parsed_sub)?));
            nested = true;
            continue;
        }
        if strict {
            return Err(OfficeError::parse(
                ParseErrorCode::Grammar,
                format!("expected <item> inside <list>, got <{}>", child.tag),
            ));
        }
        counters.warn(
            format!("<{}> inside <bullets> was ignored", child.tag),
            ParseDiagnosticCode::ContentDropped,
        );
    }

    Ok(Block::List {
        items,
        ordered: (kind == Some("number")).then_some(true),
        sublists: nested.then_some(sublists),
    })
}

fn parse_list_item(
    el: &Element,
    counters: &mut Counters,
    depth: usize,
) -> Result<(Vec<Run>, Option<Block>), OfficeError> {
    let runs = parse_runs_inner(el, counters, false, true)?;
    let mut sub: Option<Block> = None;
    for child in el.element_children() {
        if is_nested_list_tag(&child.tag) {
            let next = parse_sublist(child, counters, depth)?;
            sub = Some(merge_sublists(sub, next)?);
        }
    }
    Ok((runs, sub))
}

fn parse_sublist(
    el: &Element,
    counters: &mut Counters,
    parent_depth: usize,
) -> Result<Block, OfficeError> {
    counters.bump_node()?;
    parse_list_like(el, counters, parent_depth + 1, el.tag == "list")
}

fn merge_sublists(a: Option<Block>, b: Block) -> Result<Block, OfficeError> {
    let Some(a) = a else {
        return Ok(b);
    };
    let (
        Block::List {
            items: mut a_items,
            ordered: a_ord,
            sublists: a_subs,
        },
        Block::List {
            items: b_items,
            ordered: b_ord,
            sublists: b_subs,
        },
    ) = (a, b)
    else {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            "internal error merging sublists",
        ));
    };
    if a_ord.unwrap_or(false) != b_ord.unwrap_or(false) {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            "cannot merge nested lists with mixed bullet/number markers inside one <item>",
        ));
    }
    let a_len = a_items.len();
    let b_len = b_items.len();
    a_items.extend(b_items);
    let mut subs = a_subs.unwrap_or_else(|| vec![None; a_len]);
    subs.resize(a_len, None);
    let mut rhs = b_subs.unwrap_or_else(|| vec![None; b_len]);
    rhs.resize(b_len, None);
    subs.extend(rhs);
    let has_nested = subs.iter().any(Option::is_some);
    Ok(Block::List {
        items: a_items,
        ordered: a_ord,
        sublists: has_nested.then_some(subs),
    })
}

pub(crate) fn parse_table(el: &Element, counters: &mut Counters) -> Result<Block, OfficeError> {
    let mut rows = Vec::new();
    for row_el in el.element_children() {
        if row_el.tag != "row" {
            return Err(OfficeError::parse(
                ParseErrorCode::Grammar,
                format!("expected <row> inside <table>, got <{}>", row_el.tag),
            ));
        }
        let mut cells = Vec::new();
        for cell_el in row_el.element_children() {
            if cell_el.tag != "cell" {
                return Err(OfficeError::parse(
                    ParseErrorCode::Grammar,
                    format!("expected <cell> inside <row>, got <{}>", cell_el.tag),
                ));
            }
            cells.push(parse_runs(cell_el, counters)?);
        }
        rows.push(cells);
    }
    Ok(Block::Table { rows })
}

pub(crate) fn parse_chart(el: &Element) -> Result<Block, OfficeError> {
    let kind = el.attr("kind").unwrap_or("");
    if !matches!(kind, "bar" | "line" | "pie" | "doughnut" | "area") {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            format!("<chart kind=\"{kind}\"> must be bar|line|pie|doughnut|area"),
        ));
    }
    let mut labels: Option<Vec<String>> = None;
    let mut series: Vec<ChartSeries> = Vec::new();
    for child in el.element_children() {
        match child.tag.as_str() {
            "labels" => {
                if labels.is_some() {
                    return Err(OfficeError::parse(
                        ParseErrorCode::Grammar,
                        "only one <labels> is allowed in <chart>",
                    ));
                }
                let parsed: Vec<String> = if child.has_element_children() {
                    let mut list = Vec::new();
                    for lbl in child.element_children() {
                        if lbl.tag != "label" || lbl.has_element_children() {
                            return Err(OfficeError::parse(
                                ParseErrorCode::Grammar,
                                "<labels> requires plain-text <label> children",
                            ));
                        }
                        list.push(lbl.text_content());
                    }
                    list
                } else {
                    child
                        .text_content()
                        .split(',')
                        .map(|s| s.trim().to_string())
                        .collect()
                };
                if parsed.iter().any(|s| s.is_empty()) {
                    return Err(OfficeError::parse(
                        ParseErrorCode::Grammar,
                        "<labels> contains an empty label",
                    ));
                }
                for l in &parsed {
                    check_text(l, "chart label")?;
                }
                labels = Some(parsed);
            }
            "series" => {
                let name = child
                    .attr("name")
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("Series {}", series.len() + 1));
                check_text(&name, "series name")?;
                let text = child.text_content();
                let mut values = Vec::new();
                for part in text.split(',') {
                    let t = part.trim();
                    if t.is_empty() {
                        return Err(OfficeError::parse(
                            ParseErrorCode::Grammar,
                            format!("<series name=\"{name}\"> contains an empty value"),
                        ));
                    }
                    let n: f64 = t.parse().map_err(|_| {
                        OfficeError::parse(
                            ParseErrorCode::Grammar,
                            format!("<series name=\"{name}\"> contains non-numeric value \"{t}\""),
                        )
                    })?;
                    if !n.is_finite() {
                        return Err(OfficeError::parse(
                            ParseErrorCode::Grammar,
                            format!("<series name=\"{name}\"> contains non-finite value \"{t}\""),
                        ));
                    }
                    values.push(n);
                }
                series.push(ChartSeries { name, values });
            }
            other => {
                return Err(OfficeError::parse(
                    ParseErrorCode::Grammar,
                    format!("expected <labels> or <series> inside <chart>, got <{other}>"),
                ));
            }
        }
    }

    let labels = labels
        .filter(|l| !l.is_empty())
        .ok_or_else(|| OfficeError::parse(ParseErrorCode::Grammar, "<chart> requires <labels>"))?;
    if labels.len() > limits::MAX_CHART_LABELS {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            format!("maximum {} labels in <chart>", limits::MAX_CHART_LABELS),
        ));
    }
    if series.is_empty() {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            "<chart> requires at least one <series>",
        ));
    }
    if series.len() > limits::MAX_CHART_SERIES {
        return Err(OfficeError::parse(
            ParseErrorCode::Grammar,
            format!("maximum {} series in <chart>", limits::MAX_CHART_SERIES),
        ));
    }
    for s in &series {
        if s.values.len() != labels.len() {
            return Err(OfficeError::parse(
                ParseErrorCode::Grammar,
                format!(
                    "<series name=\"{}\">: {} values for {} labels",
                    s.name,
                    s.values.len(),
                    labels.len()
                ),
            ));
        }
    }
    let title = match el.attr("title") {
        Some(t) => {
            check_text(t, "<chart title>")?;
            Some(t.to_string())
        }
        None => None,
    };
    Ok(Block::Chart {
        kind: kind.to_string(),
        title,
        labels,
        series,
    })
}
