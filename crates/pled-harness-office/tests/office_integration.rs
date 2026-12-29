//! End-to-end integration tests: DSL -> build DOCX/PPTX/XLSX -> ZIP checks -> read back to Markdown.

use std::io::{Cursor, Read, Write};

use pled_harness_office::{
    MAX_FILE_BYTES, OfficeError, OutputFormat, ParseDiagnosticCode, ParseErrorCode, build_dsl,
    parse_dsl, read_to_markdown,
};

fn zip_part(bytes: &[u8], name: &str) -> String {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).expect("valid zip");
    let mut out = String::new();
    z.by_name(name)
        .unwrap_or_else(|_| panic!("missing zip part {name}"))
        .read_to_string(&mut out)
        .expect("utf8 xml part");
    out
}

#[test]
fn docx_build_and_read_roundtrip() {
    let dsl = r#"
    <document>
      <heading level="1">Quarterly Architecture Review</heading>
      <paragraph>Latency dropped by <b>42%</b> after batching.</paragraph>
      <list type="bullet">
        <item>Zero C dependencies</item>
        <item>Bounded ZIP and XML budgets</item>
      </list>
      <table>
        <row><cell>Service</cell><cell>P99</cell></row>
        <row><cell>Converter</cell><cell>18ms</cell></row>
      </table>
    </document>
    "#;
    let (bytes, warnings) = build_dsl(dsl, OutputFormat::Docx).expect("build docx");
    assert!(warnings.is_empty());

    assert!(zip_part(&bytes, "[Content_Types].xml").contains("word/document.xml"));
    assert!(zip_part(&bytes, "_rels/.rels").contains("word/document.xml"));
    assert!(zip_part(&bytes, "word/document.xml").contains("Quarterly Architecture Review"));

    let md = read_to_markdown(&bytes, "docx").expect("read docx");
    assert!(md.contains("# Quarterly Architecture Review"), "{md}");
    assert!(
        md.contains("Latency dropped by **42%** after batching."),
        "{md}"
    );
    assert!(md.contains("- Zero C dependencies"), "{md}");
    assert!(md.contains("| **Service** | **P99** |"), "{md}");
    assert!(md.contains("| Converter | 18ms |"), "{md}");
}

#[test]
fn pptx_build_and_read_roundtrip() {
    let dsl = r#"
    <presentation theme="clean" brand="Pled">
      <slide layout="title">
        <eyebrow>STAGE ONE</eyebrow>
        <title>Native Office Pipeline</title>
        <subtitle>Compact XML to OOXML</subtitle>
        <notes>Mention musl static builds.</notes>
      </slide>
      <slide layout="two-column">
        <title>Highlights</title>
        <column><paragraph>Pure Rust writers</paragraph></column>
        <column><bullets><item>DOCX</item><item>PPTX</item><item>XLSX</item></bullets></column>
      </slide>
    </presentation>
    "#;
    let (bytes, warnings) = build_dsl(dsl, OutputFormat::Pptx).expect("build pptx");
    assert!(warnings.is_empty());

    assert!(zip_part(&bytes, "[Content_Types].xml").contains("/ppt/slides/slide1.xml"));
    assert!(zip_part(&bytes, "[Content_Types].xml").contains("/ppt/slides/slide2.xml"));
    assert!(zip_part(&bytes, "ppt/_rels/presentation.xml.rels").contains("slides/slide1.xml"));
    assert!(zip_part(&bytes, "ppt/slides/slide1.xml").contains("Native Office Pipeline"));

    let md = read_to_markdown(&bytes, "pptx").expect("read pptx");
    assert!(md.contains("## Slide 1"), "{md}");
    assert!(md.contains("Native Office Pipeline"), "{md}");
    assert!(md.contains("> Notes: Mention musl static builds."), "{md}");
    assert!(md.contains("## Slide 2"), "{md}");
    assert!(md.contains("Pure Rust writers"), "{md}");
    assert!(md.contains("XLSX"), "{md}");
}

#[test]
fn xlsx_build_and_read_roundtrip() {
    let dsl = r##"
    <workbook title="Infra Costs" date-system="1900">
      <worksheet name="Costs" widths="22,14" freeze-rows="1">
        <row height="24"><cell bold="true">Service</cell><cell bold="true">USD</cell></row>
        <row><cell>Compute</cell><cell type="number" format="#,##0.00">420.5</cell></row>
        <row><cell>Storage</cell><cell type="number" format="#,##0.00">79.5</cell></row>
        <row><cell>Total</cell><cell type="formula">SUM(B2:B3)</cell></row>
      </worksheet>
    </workbook>
    "##;
    let (bytes, warnings) = build_dsl(dsl, OutputFormat::Xlsx).expect("build xlsx");
    assert!(warnings.is_empty());

    assert!(zip_part(&bytes, "[Content_Types].xml").contains("/xl/worksheets/sheet1.xml"));
    assert!(zip_part(&bytes, "xl/_rels/workbook.xml.rels").contains("worksheets/sheet1.xml"));
    assert!(zip_part(&bytes, "xl/workbook.xml").contains("fullCalcOnLoad=\"1\""));
    assert!(zip_part(&bytes, "xl/worksheets/sheet1.xml").contains("<f>SUM(B2:B3)</f><v>500</v>"));

    let md = read_to_markdown(&bytes, "xlsx").expect("read xlsx");
    assert!(md.contains("## Costs"), "{md}");
    assert!(md.contains("| Service | USD |"), "{md}");
    assert!(md.contains("| Compute | 420.5 |"), "{md}");
    assert!(md.contains("| Storage | 79.5 |"), "{md}");
    // Saved with cached formula evaluation result.
    assert!(md.contains("| Total | 500 |"), "{md}");
}

#[test]
fn pdf_extension_builds_all_three_roots_and_rejects_mismatches_and_limits() {
    assert_eq!(
        OutputFormat::from_extension("pdf").unwrap(),
        OutputFormat::Pdf
    );

    let (pdf_doc, _) = build_dsl(
        "<document><heading level=\"1\">Report / Отчёт</heading><paragraph>Body</paragraph></document>",
        OutputFormat::Pdf,
    )
    .expect("build document pdf");
    assert!(pdf_doc.starts_with(b"%PDF-"));

    let (pdf_deck, _) = build_dsl(
        "<presentation><slide layout=\"title\"><title>Slide / Слайд</title></slide></presentation>",
        OutputFormat::Pdf,
    )
    .expect("build deck pdf");
    assert!(pdf_deck.starts_with(b"%PDF-"));

    let (pdf_wb, _) = build_dsl(
        "<workbook><worksheet name=\"S\"><row><cell>A</cell></row><row><cell type=\"formula\">=2+3</cell></row></worksheet></workbook>",
        OutputFormat::Pdf,
    )
    .expect("build workbook pdf");
    assert!(pdf_wb.starts_with(b"%PDF-"));

    // Root/format mismatch rejected clearly.
    assert!(matches!(
        build_dsl(
            "<document><paragraph>hi</paragraph></document>",
            OutputFormat::Xlsx
        ),
        Err(OfficeError::IncompatibleFormat { .. })
    ));
    assert!(matches!(
        build_dsl(
            "<workbook><worksheet name=\"S\"><row><cell>x</cell></row></worksheet></workbook>",
            OutputFormat::Docx
        ),
        Err(OfficeError::IncompatibleFormat { .. })
    ));

    // Diagram and formula rejected clearly on build.
    assert!(matches!(
        build_dsl(
            "<document><diagram type=\"erd\">{\"entities\":[]}</diagram></document>",
            OutputFormat::Docx
        ),
        Err(OfficeError::UnsupportedNode(_))
    ));
    assert!(matches!(
        build_dsl(
            "<document><formula number=\"1\">x^2</formula></document>",
            OutputFormat::Docx
        ),
        Err(OfficeError::UnsupportedNode(_))
    ));

    // Warnings vs errors semantics.
    let warned = parse_dsl("<document bogus=\"1\"><paragraph>ok</paragraph></document>").unwrap();
    assert_eq!(warned.diagnostics.len(), 1);
    assert_eq!(warned.diagnostics[0].code, ParseDiagnosticCode::Ignored);

    let bad = parse_dsl("<document><unknown/></document>").unwrap_err();
    assert!(matches!(
        bad,
        OfficeError::Parse {
            code: ParseErrorCode::Grammar,
            ..
        }
    ));

    // Oversized input limit.
    let huge = vec![b'x'; MAX_FILE_BYTES + 1];
    assert!(matches!(
        read_to_markdown(&huge, "docx"),
        Err(OfficeError::Limit(_))
    ));

    // Too many ZIP entries limit.
    let mut zw = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for i in 0..=pled_harness_office::ooxml::MAX_ZIP_ENTRIES {
        zw.start_file(format!("e{i}.txt"), opts).unwrap();
        zw.write_all(b"x").unwrap();
    }
    let too_many = zw.finish().unwrap().into_inner();
    assert!(matches!(
        read_to_markdown(&too_many, "docx"),
        Err(OfficeError::Limit(_))
    ));
}
