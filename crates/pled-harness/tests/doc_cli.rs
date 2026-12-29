//! Process-level exit-code and end-to-end checks for `pled doc check` and `pled doc build`.

use std::process::Command;

fn pled_bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_pled"))
}

#[test]
fn doc_check_and_build_exit_codes() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let doc_xml = tmp.path().join("doc.xml");
    let deck_xml = tmp.path().join("deck.xml");
    let wb_xml = tmp.path().join("wb.xml");
    let warn_xml = tmp.path().join("warn.xml");
    let bad_xml = tmp.path().join("bad.xml");

    std::fs::write(
        &doc_xml,
        "<document><heading level=\"1\">Title</heading><paragraph>Body</paragraph></document>",
    )
    .unwrap();
    std::fs::write(
        &deck_xml,
        "<presentation theme=\"midnight\"><slide layout=\"title\"><title>Slide One</title><notes>Note</notes></slide></presentation>",
    )
    .unwrap();
    std::fs::write(
        &wb_xml,
        "<workbook><worksheet name=\"Budget\"><row><cell>Item</cell><cell>USD</cell></row><row><cell>Host</cell><cell type=\"number\">10</cell></row><row><cell>Total</cell><cell type=\"formula\">SUM(B2:B2)</cell></row></worksheet></workbook>",
    )
    .unwrap();
    std::fs::write(
        &warn_xml,
        "<document unknown=\"1\"><paragraph>Body</paragraph></document>",
    )
    .unwrap();
    std::fs::write(&bad_xml, "<document><nope/></document>").unwrap();

    // Valid check -> exit 0.
    let res = pled_bin()
        .args(["doc", "check"])
        .arg(&doc_xml)
        .output()
        .unwrap();
    assert_eq!(
        res.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&res.stderr)
    );

    // Warning check -> exit 0 with warning on stderr.
    let res = pled_bin()
        .args(["doc", "check"])
        .arg(&warn_xml)
        .output()
        .unwrap();
    assert_eq!(
        res.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&res.stderr)
    );
    assert!(String::from_utf8_lossy(&res.stderr).contains("warning"));

    // Invalid check -> exit 1 with error on stderr.
    let res = pled_bin()
        .args(["doc", "check"])
        .arg(&bad_xml)
        .output()
        .unwrap();
    assert_eq!(
        res.status.code(),
        Some(1),
        "stdout: {}",
        String::from_utf8_lossy(&res.stdout)
    );
    assert!(!res.stderr.is_empty());

    // Build .docx, .pptx, .xlsx -> exit 0 and readable round-trip.
    let out_docx = tmp.path().join("out.docx");
    let res = pled_bin()
        .args(["doc", "build"])
        .arg(&doc_xml)
        .arg("-o")
        .arg(&out_docx)
        .output()
        .unwrap();
    assert_eq!(
        res.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&res.stderr)
    );
    let md =
        pled_harness_office::read_to_markdown(&std::fs::read(&out_docx).unwrap(), "docx").unwrap();
    assert!(md.contains("# Title") && md.contains("Body"), "{md}");

    let out_pptx = tmp.path().join("out.pptx");
    let res = pled_bin()
        .args(["doc", "build"])
        .arg(&deck_xml)
        .arg("-o")
        .arg(&out_pptx)
        .output()
        .unwrap();
    assert_eq!(
        res.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&res.stderr)
    );
    let md =
        pled_harness_office::read_to_markdown(&std::fs::read(&out_pptx).unwrap(), "pptx").unwrap();
    assert!(
        md.contains("Slide One") && md.contains("> Notes: Note"),
        "{md}"
    );

    let out_xlsx = tmp.path().join("out.xlsx");
    let res = pled_bin()
        .args(["doc", "build"])
        .arg(&wb_xml)
        .arg("-o")
        .arg(&out_xlsx)
        .output()
        .unwrap();
    assert_eq!(
        res.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&res.stderr)
    );
    let md =
        pled_harness_office::read_to_markdown(&std::fs::read(&out_xlsx).unwrap(), "xlsx").unwrap();
    assert!(md.contains("## Budget") && md.contains("Host"), "{md}");

    // Build .pdf -> exit 0 and writes valid PDF bytes.
    let out_pdf = tmp.path().join("out.pdf");
    let res = pled_bin()
        .args(["doc", "build"])
        .arg(&doc_xml)
        .arg("-o")
        .arg(&out_pdf)
        .output()
        .unwrap();
    assert_eq!(
        res.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&res.stderr)
    );
    let pdf_bytes = std::fs::read(&out_pdf).unwrap();
    assert!(pdf_bytes.starts_with(b"%PDF-"), "expected PDF header");

    // Build mismatched root/format -> exit 1.
    let res = pled_bin()
        .args(["doc", "build"])
        .arg(&doc_xml)
        .arg("-o")
        .arg(tmp.path().join("wrong.xlsx"))
        .output()
        .unwrap();
    assert_eq!(res.status.code(), Some(1));
}

#[test]
fn blocking_diagnostic_fails_check_and_build_without_writing_a_file() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let src = tmp.path().join("drop.xml");
    // <toc> is document-only; on a slide it would be silently dropped.
    std::fs::write(
        &src,
        "<presentation><slide layout=\"content\"><title>Hi</title><toc/></slide></presentation>",
    )
    .unwrap();

    let check = pled_bin()
        .args(["doc", "check"])
        .arg(&src)
        .output()
        .unwrap();
    assert_eq!(check.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&check.stderr).contains("<toc>"));

    let out = tmp.path().join("out.pptx");
    let build = pled_bin()
        .args(["doc", "build"])
        .arg(&src)
        .arg("-o")
        .arg(&out)
        .output()
        .unwrap();
    assert_eq!(build.status.code(), Some(1));
    assert!(!out.exists(), "a partial file must not be written");
}

#[test]
fn bundled_skill_xml_examples_all_check_and_build() {
    let skill_md = include_str!("../../pled-harness-skills/bundled/office-documents/SKILL.md");
    let mut examples = Vec::new();
    let mut rest = skill_md;
    while let Some(start) = rest.find("```xml\n") {
        let after = &rest[start + "```xml\n".len()..];
        let end = after.find("\n```").expect("closing fence");
        examples.push(&after[..end]);
        rest = &after[end + 4..];
    }
    assert_eq!(examples.len(), 3, "expected one example per root");

    let tmp = tempfile::tempdir().expect("tempdir");
    for (i, (xml, ext)) in examples
        .into_iter()
        .zip(["docx", "pptx", "xlsx"])
        .enumerate()
    {
        let in_path = tmp.path().join(format!("ex{i}.xml"));
        let out_path = tmp.path().join(format!("ex{i}.{ext}"));
        std::fs::write(&in_path, xml).unwrap();
        let check = pled_bin()
            .args(["doc", "check"])
            .arg(&in_path)
            .output()
            .unwrap();
        assert_eq!(
            check.status.code(),
            Some(0),
            "example {i} failed check: {}",
            String::from_utf8_lossy(&check.stderr)
        );
        let build = pled_bin()
            .args(["doc", "build"])
            .arg(&in_path)
            .arg("-o")
            .arg(&out_path)
            .output()
            .unwrap();
        assert_eq!(
            build.status.code(),
            Some(0),
            "example {i} failed build: {}",
            String::from_utf8_lossy(&build.stderr)
        );
        assert!(std::fs::read(&out_path).unwrap().starts_with(b"PK"));
    }
}

/// Build a minimal valid two-page PDF with extractable text on each page.
fn minimal_two_page_pdf(page1: &str, page2: &str) -> Vec<u8> {
    let stream1 = format!("BT /F1 12 Tf 72 720 Td ({page1}) Tj ET");
    let stream2 = format!("BT /F1 12 Tf 72 720 Td ({page2}) Tj ET");
    let objects = [
        "1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_string(),
        "2 0 obj\n<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>\nendobj\n".to_string(),
        "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 7 0 R >> >> /Contents 5 0 R >>\nendobj\n".to_string(),
        "4 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 7 0 R >> >> /Contents 6 0 R >>\nendobj\n".to_string(),
        format!("5 0 obj\n<< /Length {} >>\nstream\n{stream1}\nendstream\nendobj\n", stream1.len()),
        format!("6 0 obj\n<< /Length {} >>\nstream\n{stream2}\nendstream\nendobj\n", stream2.len()),
        "7 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n".to_string(),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len() + 1);
    offsets.push(0usize);
    for obj in &objects {
        offsets.push(out.len());
        out.extend_from_slice(obj.as_bytes());
    }
    let xref_pos = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n", offsets.len()).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for offset in &offsets[1..] {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
            offsets.len()
        )
        .as_bytes(),
    );
    out
}

#[test]
fn doc_read_supports_docx_xlsx_sheets_csv_pdf_pages_and_max_chars() {
    let tmp = tempfile::tempdir().expect("tempdir");

    // DOCX round-trip via `pled doc build` -> `pled doc read`.
    let doc_xml = tmp.path().join("doc.xml");
    let docx_path = tmp.path().join("doc.docx");
    std::fs::write(
        &doc_xml,
        "<document><heading level=\"1\">Quarterly</heading><paragraph>Revenue grew steadily.</paragraph></document>",
    )
    .unwrap();
    let built = pled_bin()
        .args(["doc", "build"])
        .arg(&doc_xml)
        .arg("-o")
        .arg(&docx_path)
        .output()
        .unwrap();
    assert_eq!(built.status.code(), Some(0));

    let read_docx = pled_bin()
        .args(["doc", "read"])
        .arg(&docx_path)
        .output()
        .unwrap();
    assert_eq!(
        read_docx.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&read_docx.stderr)
    );
    let stdout = String::from_utf8_lossy(&read_docx.stdout);
    assert!(
        stdout.contains("# Quarterly") && stdout.contains("Revenue grew steadily."),
        "{stdout}"
    );

    // Multi-sheet XLSX with `--sheet` and `--max-chars`.
    let wb_xml = tmp.path().join("wb.xml");
    let xlsx_path = tmp.path().join("wb.xlsx");
    std::fs::write(
        &wb_xml,
        "<workbook><worksheet name=\"Summary\"><row><cell>Item</cell><cell>Val</cell></row><row><cell>Alpha</cell><cell type=\"number\">1</cell></row></worksheet><worksheet name=\"Details\"><row><cell>Note</cell></row><row><cell>BetaDetailRow</cell></row></worksheet></workbook>",
    )
    .unwrap();
    let built = pled_bin()
        .args(["doc", "build"])
        .arg(&wb_xml)
        .arg("-o")
        .arg(&xlsx_path)
        .output()
        .unwrap();
    assert_eq!(built.status.code(), Some(0));

    let read_sheet = pled_bin()
        .args(["doc", "read"])
        .arg(&xlsx_path)
        .args(["--sheet", "Details"])
        .output()
        .unwrap();
    assert_eq!(
        read_sheet.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&read_sheet.stderr)
    );
    let stdout = String::from_utf8_lossy(&read_sheet.stdout);
    assert!(
        stdout.contains("## Details") && stdout.contains("BetaDetailRow"),
        "{stdout}"
    );
    assert!(!stdout.contains("Alpha"), "{stdout}");

    let read_capped = pled_bin()
        .args(["doc", "read"])
        .arg(&docx_path)
        .args(["--max-chars", "12"])
        .output()
        .unwrap();
    assert_eq!(read_capped.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&read_capped.stdout);
    assert!(stdout.contains("truncated at 12 chars"), "{stdout}");

    // PDF with `--pages 2`.
    let pdf_path = tmp.path().join("sample.pdf");
    std::fs::write(
        &pdf_path,
        minimal_two_page_pdf("FirstPageToken", "SecondPageToken"),
    )
    .unwrap();
    let read_pdf = pled_bin()
        .args(["doc", "read"])
        .arg(&pdf_path)
        .args(["--pages", "2"])
        .output()
        .unwrap();
    assert_eq!(
        read_pdf.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&read_pdf.stderr)
    );
    let stdout = String::from_utf8_lossy(&read_pdf.stdout);
    assert!(stdout.contains("SecondPageToken"), "{stdout}");
    assert!(!stdout.contains("FirstPageToken"), "{stdout}");
}
