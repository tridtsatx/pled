use super::*;

#[test]
fn line_col_is_one_based_and_counts_characters() {
    let source = "ab\ncdé = 1\n";
    assert_eq!(line_col(source, 0), (1, 1));
    assert_eq!(line_col(source, 3), (2, 1));
    // `=` follows the two-byte `é`: character column 5, not byte column 6.
    let eq = source.find('=').expect("has =");
    assert_eq!(line_col(source, eq), (2, 5));
    assert_eq!(line_col(source, 999), (3, 1));
}

#[test]
fn diagnostics_print_file_line_col() {
    let located = Diagnostic::at("a.toml", "x = 1\ny = 2\n", Some(6..7), "bad");
    assert_eq!(located.to_string(), "a.toml:2:1: bad");
    let whole = Diagnostic::file_level("a.toml", "too big");
    assert_eq!(whole.to_string(), "a.toml: too big");
}
