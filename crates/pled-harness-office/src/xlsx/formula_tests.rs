use crate::ast::{Doc, WorkbookCell, Worksheet};

use super::{FormulaError, FormulaValue, evaluate_workbook};

fn cell(kind: &str, value: &str) -> WorkbookCell {
    WorkbookCell {
        kind: kind.to_string(),
        value: value.to_string(),
        bold: false,
        italic: false,
        color: None,
        background: None,
        format: None,
        colspan: None,
        rowspan: None,
    }
}

fn sheet(name: &str, rows: Vec<Vec<WorkbookCell>>) -> Worksheet {
    Worksheet {
        name: name.to_string(),
        rows,
        column_widths: None,
        row_heights: None,
        freeze_rows: None,
        freeze_columns: None,
        filter: None,
        charts: None,
    }
}

#[test]
fn evaluates_arithmetic_comparisons_anchors_and_cross_sheet_refs() {
    let s1 = sheet(
        "Data",
        vec![
            vec![cell("number", "10"), cell("number", "20")],
            vec![cell("number", "30"), cell("number", "40")],
            vec![cell("formula", "=$A$1+$B$2"), cell("formula", "=2^3^2")],
            vec![
                cell("formula", "=(A1+B1)*2-10/2"),
                cell("formula", "=IF(A2>15, \"big\", \"small\")"),
            ],
        ],
    );
    let s2 = sheet(
        "Summary",
        vec![vec![
            cell("formula", "=SUM(Data!A1:B2)"),
            cell("formula", "=AVERAGE(Data!$A$1:$B$2)"),
            cell("formula", "=MIN(Data!A1:B2)"),
            cell("formula", "=MAX(Data!A1:B2)"),
            cell("formula", "=COUNT(Data!A1:B2)"),
            cell("formula", "=COUNTA(Data!A1:B2)"),
        ]],
    );
    let res = evaluate_workbook(&[s1, s2], None);
    assert_eq!(res.get(&(0, 2, 0)), Some(&FormulaValue::Number(50.0)));
    assert_eq!(res.get(&(0, 2, 1)), Some(&FormulaValue::Number(64.0)));
    assert_eq!(res.get(&(0, 3, 0)), Some(&FormulaValue::Number(55.0)));
    assert_eq!(
        res.get(&(0, 3, 1)),
        Some(&FormulaValue::Text("big".to_string()))
    );
    assert_eq!(res.get(&(1, 0, 0)), Some(&FormulaValue::Number(100.0)));
    assert_eq!(res.get(&(1, 0, 1)), Some(&FormulaValue::Number(25.0)));
    assert_eq!(res.get(&(1, 0, 2)), Some(&FormulaValue::Number(10.0)));
    assert_eq!(res.get(&(1, 0, 3)), Some(&FormulaValue::Number(40.0)));
    assert_eq!(res.get(&(1, 0, 4)), Some(&FormulaValue::Number(4.0)));
    assert_eq!(res.get(&(1, 0, 5)), Some(&FormulaValue::Number(4.0)));
}

#[test]
fn evaluates_logic_math_conditional_aggregates_and_concat() {
    let s = sheet(
        "Ops",
        vec![
            vec![cell("string", "alpha"), cell("number", "12.345")],
            vec![cell("string", "beta"), cell("number", "25")],
            vec![cell("string", "alpha-2"), cell("number", "7.655")],
            vec![
                cell("formula", "=AND(B1>10, B2=25)"),
                cell("formula", "=OR(B1>100, NOT(FALSE))"),
                cell("formula", "=ROUND(B1, 2)"),
                cell("formula", "=ROUNDUP(B1, 1)"),
                cell("formula", "=ROUNDDOWN(B1, 1)"),
                cell("formula", "=ABS(-9.5)"),
                cell("formula", "=SQRT(B2)"),
            ],
            vec![
                cell("formula", "=SUMIF(A1:A3, \"alpha*\", B1:B3)"),
                cell("formula", "=COUNTIF(B1:B3, \">=10\")"),
                cell("formula", "=CONCAT(A1, \"-\", B2)"),
                cell("formula", "=CONCATENATE(\"hi\", \" \", A2)"),
                cell("formula", "=IFERROR(1/0, 99)"),
            ],
        ],
    );
    let res = evaluate_workbook(&[s], None);
    assert_eq!(res.get(&(0, 3, 0)), Some(&FormulaValue::Bool(true)));
    assert_eq!(res.get(&(0, 3, 1)), Some(&FormulaValue::Bool(true)));
    assert_eq!(res.get(&(0, 3, 2)), Some(&FormulaValue::Number(12.35)));
    assert_eq!(res.get(&(0, 3, 3)), Some(&FormulaValue::Number(12.4)));
    assert_eq!(res.get(&(0, 3, 4)), Some(&FormulaValue::Number(12.3)));
    assert_eq!(res.get(&(0, 3, 5)), Some(&FormulaValue::Number(9.5)));
    assert_eq!(res.get(&(0, 3, 6)), Some(&FormulaValue::Number(5.0)));
    assert_eq!(res.get(&(0, 4, 0)), Some(&FormulaValue::Number(20.0)));
    assert_eq!(res.get(&(0, 4, 1)), Some(&FormulaValue::Number(2.0)));
    assert_eq!(
        res.get(&(0, 4, 2)),
        Some(&FormulaValue::Text("alpha-25".to_string()))
    );
    assert_eq!(
        res.get(&(0, 4, 3)),
        Some(&FormulaValue::Text("hi beta".to_string()))
    );
    assert_eq!(res.get(&(0, 4, 4)), Some(&FormulaValue::Number(99.0)));
}

#[test]
fn detects_cycles_and_emits_excel_errors() {
    let s = sheet(
        "Errors",
        vec![
            vec![
                cell("formula", "=B1+1"),
                cell("formula", "=A1+1"),
                cell("formula", "=1/0"),
                cell("formula", "=UNKNOWNFN(1)"),
                cell("formula", "=Missing!A1"),
                cell("formula", "=\"abc\"+1"),
                cell("formula", "=SQRT(-4)"),
                cell("formula", "=SUM("),
            ],
            vec![cell("formula", "=IFERROR(A1, 42)")],
        ],
    );
    let res = evaluate_workbook(&[s], None);
    assert_eq!(
        res.get(&(0, 0, 0)),
        Some(&FormulaValue::Error(FormulaError::Cycle))
    );
    assert_eq!(
        res.get(&(0, 0, 1)),
        Some(&FormulaValue::Error(FormulaError::Cycle))
    );
    assert_eq!(
        res.get(&(0, 0, 2)),
        Some(&FormulaValue::Error(FormulaError::Div0))
    );
    assert_eq!(
        res.get(&(0, 0, 3)),
        Some(&FormulaValue::Error(FormulaError::Name))
    );
    assert_eq!(
        res.get(&(0, 0, 4)),
        Some(&FormulaValue::Error(FormulaError::Ref))
    );
    assert_eq!(
        res.get(&(0, 0, 5)),
        Some(&FormulaValue::Error(FormulaError::Value))
    );
    assert_eq!(
        res.get(&(0, 0, 6)),
        Some(&FormulaValue::Error(FormulaError::Num))
    );
    assert_eq!(
        res.get(&(0, 0, 7)),
        Some(&FormulaValue::Error(FormulaError::Value))
    );
    assert_eq!(res.get(&(0, 1, 0)), Some(&FormulaValue::Number(42.0)));
}

#[test]
fn quotes_sheet_names_and_skips_formula_free_workbooks() {
    let doc = Doc::Workbook {
        title: None,
        date_system: None,
        worksheets: vec![sheet("Plain", vec![vec![cell("number", "1")]])],
    };
    let Doc::Workbook { worksheets, .. } = doc else {
        panic!("expected workbook");
    };
    assert!(evaluate_workbook(&worksheets, None).is_empty());

    let s1 = sheet("Лист 1", vec![vec![cell("number", "7")]]);
    let s2 = sheet("Out", vec![vec![cell("formula", "='Лист 1'!$A$1*3")]]);
    let res = evaluate_workbook(&[s1, s2], None);
    assert_eq!(res.get(&(1, 0, 0)), Some(&FormulaValue::Number(21.0)));
}
