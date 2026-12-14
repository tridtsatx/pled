use super::*;

#[test]
fn strict_csv_and_delimiter_detection() {
    let ok = parse_strict("a;b\r\n\"x;1\";\"he said \"\"hi\"\"\"\n\n3;4", ';').unwrap();
    assert_eq!(ok.len(), 3);
    assert_eq!(ok[1].1, vec!["x;1", "he said \"hi\""]);
    assert_eq!(ok[2].0, 4);
    for bad in ["a;b\n1", "a;\"b\n", "a;x\"y", "\"a\"x;b", ""] {
        assert!(parse_strict(bad, ';').is_err(), "{bad:?}");
    }
    assert_eq!(detect_delimiter("\"a,b,c\";d\n1;2"), ';');
    assert_eq!(detect_delimiter("a,b,c\n1,2,3"), ',');
    assert_eq!(detect_delimiter("a\tb\n1\t2"), '\t');
}

#[test]
fn csv_to_markdown_and_budgets() {
    let csv = b"Item,Amount\nHosting,12.50\nSupport,3.25\n";
    let md = to_markdown(csv, "csv", &TableOptions::default()).unwrap();
    assert!(md.contains("## CSV"), "{md}");
    assert!(md.contains("| Item | Amount |"), "{md}");
    assert!(md.contains("| Hosting | 12.50 |"), "{md}");

    let err = read_tables(
        csv,
        "csv",
        &TableOptions {
            max_rows: Some(2),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert!(matches!(err, OfficeError::Limit(_)), "{err}");
}

#[test]
fn markdown_output_past_the_cap_is_a_limit_error() {
    let csv = format!("a,b\n{}\n", vec!["x".repeat(40) + ",y"; 20].join("\n"));
    let tables = read_tables(csv.as_bytes(), "csv", &TableOptions::default()).unwrap();
    assert!(tables_to_markdown_capped(&tables, 4096).is_ok());
    let err = tables_to_markdown_capped(&tables, 256).unwrap_err();
    assert!(matches!(err, OfficeError::Limit(_)), "{err}");
}

#[test]
fn excel_serial_dates_format_as_iso() {
    assert_eq!(
        excel_serial_to_iso(45000.0, false).as_deref(),
        Some("2023-03-15")
    );
    assert_eq!(
        excel_serial_to_iso(25569.0, false).as_deref(),
        Some("1970-01-01")
    );
    assert_eq!(
        excel_serial_to_iso(24107.0, true).as_deref(),
        Some("1970-01-01")
    );
}
