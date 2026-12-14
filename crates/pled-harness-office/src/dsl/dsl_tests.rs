use crate::ast::Doc;
use crate::error::{OfficeError, ParseDiagnosticCode, ParseErrorCode};

use super::parse_dsl;

#[test]
fn parses_valid_document_with_inline_furniture_and_bare_markup() {
    let xml = r#"
    <document style="gost" font="Times New Roman" size="14">
      <header align="right">Page {{page}} / {{pages}}</header>
      <heading level="1">СОДЕРЖАНИЕ</heading>
      <toc levels="2"/>
      <heading level="1">Intro</heading>
      <paragraph>Compare a & b when x < 20<footnote>First note.</footnote>.</paragraph>
      <list type="number">
        <item>One<list type="bullet"><item>Sub</item></list></item>
      </list>
      <pagebreak/>
      <figures title="List of Figures"/>
    </document>
    "#;
    let parsed = parse_dsl(xml).expect("parse document");
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let Doc::Document {
        children,
        page,
        header,
        footnotes,
        ..
    } = parsed.doc
    else {
        panic!("expected document");
    };
    assert!(page.is_some());
    assert!(header.is_some());
    assert_eq!(footnotes.as_ref().map(Vec::len), Some(1));
    // Heading "СОДЕРЖАНИЕ" before <toc/> folded into Toc.title.
    assert!(matches!(
        &children[0],
        crate::ast::Block::Toc {
            title: Some(t),
            max_level: 2
        } if t == "СОДЕРЖАНИЕ"
    ));
}

#[test]
fn unknown_attributes_warn_while_unknown_tags_and_bad_values_error() {
    let xml = r#"<document extra="foo"><paragraph align="left">Hi</paragraph></document>"#;
    let parsed = parse_dsl(xml).expect("unknown attr should warn");
    assert_eq!(parsed.diagnostics.len(), 1);
    assert_eq!(parsed.diagnostics[0].code, ParseDiagnosticCode::Ignored);
    assert!(!parsed.diagnostics[0].blocking);

    let bad_tag = r#"<document><marquee>No</marquee></document>"#;
    let err = parse_dsl(bad_tag).unwrap_err();
    assert!(matches!(
        err,
        OfficeError::Parse {
            code: ParseErrorCode::Grammar,
            ..
        }
    ));

    let bad_val = r#"<document><paragraph align="diagonal">No</paragraph></document>"#;
    assert!(matches!(
        parse_dsl(bad_val),
        Err(OfficeError::Parse {
            code: ParseErrorCode::Grammar,
            ..
        })
    ));
}

#[test]
fn doc_only_in_deck_warns_and_nested_footnotes_error() {
    let deck = r##"
    <presentation theme="midnight" accent="#10b981">
      <slide layout="content">
        <title>Hi</title>
        <toc/>
        <paragraph>Text<footnote>dropped</footnote></paragraph>
      </slide>
    </presentation>
    "##;
    let parsed = parse_dsl(deck).expect("deck parses with warnings");
    assert!(parsed.has_blocking_diagnostics());
    assert!(parsed.diagnostics.len() >= 2);

    let nested_fn = r#"<document><paragraph>A<footnote>B<footnote>C</footnote></footnote></paragraph></document>"#;
    assert!(parse_dsl(nested_fn).is_err());

    let mixed_sub = r#"<document><list><item>A<list type="bullet"><item>b</item></list><list type="number"><item>1</item></list></item></list></document>"#;
    assert!(parse_dsl(mixed_sub).is_err());
}

#[test]
fn workbook_is_strict_about_attributes_formulas_and_merges() {
    let ok = r##"
    <workbook title="Budget" date-system="1900">
      <worksheet name="Sheet1" widths="20,14" freeze-rows="1">
        <row height="24"><cell bold="true" colspan="2">Header</cell><cell/></row>
        <row><cell>=literal string</cell><cell type="formula">SUM(B1:B1)</cell></row>
        <row><cell type="number" format="#,##0.00">42.5</cell><cell type="date">2026-11-02</cell></row>
      </worksheet>
    </workbook>
    "##;
    let parsed = parse_dsl(ok).expect("valid workbook");
    assert!(parsed.diagnostics.is_empty());

    let unknown_attr =
        r#"<workbook foo="1"><worksheet name="S"><row><cell>a</cell></row></worksheet></workbook>"#;
    assert!(parse_dsl(unknown_attr).is_err());

    let net_formula = r#"<workbook><worksheet name="S"><row><cell type="formula">WEBSERVICE("https://x")</cell></row></worksheet></workbook>"#;
    assert!(parse_dsl(net_formula).is_err());

    let hidden_merge = r#"<workbook><worksheet name="S"><row><cell colspan="2">A</cell><cell>B</cell></row></worksheet></workbook>"#;
    assert!(parse_dsl(hidden_merge).is_err());
}

#[test]
fn invalid_toc_levels_is_an_error() {
    for bad in ["x", "4", "12", ""] {
        let src = format!(r#"<document><toc levels="{bad}"/></document>"#);
        assert!(
            matches!(
                parse_dsl(&src),
                Err(OfficeError::Parse {
                    code: ParseErrorCode::Grammar,
                    ..
                })
            ),
            "levels={bad:?}"
        );
    }
}

#[test]
fn blocking_diagnostics_fail_build_instead_of_dropping_content() {
    let deck =
        r#"<presentation><slide layout="content"><title>Hi</title><toc/></slide></presentation>"#;
    let parsed = parse_dsl(deck).expect("deck parses with warnings");
    let err = parsed.ensure_nothing_dropped().unwrap_err();
    assert!(matches!(err, OfficeError::Validation(m) if m.contains("<toc>")));
    assert!(crate::build_dsl(deck, crate::OutputFormat::Pptx).is_err());

    let clean = parse_dsl(r#"<document bogus="1"><paragraph>ok</paragraph></document>"#).unwrap();
    assert!(clean.ensure_nothing_dropped().is_ok());
}
