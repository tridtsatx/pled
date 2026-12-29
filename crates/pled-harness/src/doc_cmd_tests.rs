use clap::Parser;

use super::{DocAction, run_with_io};
use crate::cli::{Cli, Command};

#[test]
fn clap_parses_doc_build_check_and_read() {
    let cli = Cli::try_parse_from(["pled", "doc", "build", "in.xml", "-o", "out.docx"])
        .expect("parse doc build");
    assert!(matches!(
        cli.command,
        Some(Command::Doc {
            action: DocAction::Build { .. }
        })
    ));

    let cli = Cli::try_parse_from(["pled", "doc", "check", "in.xml"]).expect("parse doc check");
    assert!(matches!(
        cli.command,
        Some(Command::Doc {
            action: DocAction::Check { .. }
        })
    ));

    let cli = Cli::try_parse_from([
        "pled",
        "doc",
        "read",
        "report.pdf",
        "--pages",
        "1-3",
        "--max-chars",
        "500",
    ])
    .expect("parse doc read pdf");
    assert!(matches!(
        cli.command,
        Some(Command::Doc {
            action: DocAction::Read {
                ref pages,
                ref sheet,
                max_chars,
                ..
            }
        }) if pages.as_deref() == Some("1-3") && sheet.is_none() && max_chars == Some(500)
    ));

    let cli = Cli::try_parse_from(["pled", "doc", "read", "book.xlsx", "--sheet", "Budget"])
        .expect("parse doc read xlsx");
    assert!(matches!(
        cli.command,
        Some(Command::Doc {
            action: DocAction::Read { ref sheet, .. }
        }) if sheet.as_deref() == Some("Budget")
    ));
}

#[test]
fn doc_read_helpers_filter_sheets_truncate_and_reject_invalid_options() {
    let wb = "## Summary\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n\n## HiddenTab (hidden)\n\n| C |\n| --- |\n| 3 |\n";
    let summary = super::read::extract_sheet_section(wb, "Summary").expect("summary");
    assert!(summary.starts_with("## Summary"), "{summary}");
    assert!(!summary.contains("HiddenTab"), "{summary}");

    let hidden = super::read::extract_sheet_section(wb, "HiddenTab").expect("hidden");
    assert!(hidden.starts_with("## HiddenTab (hidden)"), "{hidden}");

    let err = super::read::extract_sheet_section(wb, "Missing").unwrap_err();
    assert!(err.to_string().contains("Summary, HiddenTab"), "{err}");

    let (slice, notice) = super::read::truncate_chars("héllo world", 5, true);
    assert_eq!(slice, "héllo");
    let notice = notice.expect("truncated");
    assert!(
        notice.contains("truncated at 5 chars (11 total)"),
        "{notice}"
    );
    assert!(notice.contains("--pages"), "{notice}");

    let (full, notice) = super::read::truncate_chars("abc", 10, false);
    assert_eq!(full, "abc");
    assert!(notice.is_none());

    assert_eq!(
        super::read::format_page_list(&[1, 2, 3, 5, 7, 8]),
        "1-3,5,7-8"
    );

    let (mut out, mut err) = (Vec::new(), Vec::new());
    let unsupported = run_with_io(
        DocAction::Read {
            input: "notes.txt".into(),
            pages: None,
            sheet: None,
            max_chars: None,
        },
        &mut out,
        &mut err,
    )
    .unwrap_err();
    assert!(
        unsupported.to_string().contains("unsupported"),
        "{unsupported}"
    );

    let pages_on_docx = run_with_io(
        DocAction::Read {
            input: "report.docx".into(),
            pages: Some("1".into()),
            sheet: None,
            max_chars: None,
        },
        &mut out,
        &mut err,
    )
    .unwrap_err();
    assert!(
        pages_on_docx.to_string().contains("--pages"),
        "{pages_on_docx}"
    );

    let sheet_on_pdf = run_with_io(
        DocAction::Read {
            input: "report.pdf".into(),
            pages: None,
            sheet: Some("Sheet1".into()),
            max_chars: None,
        },
        &mut out,
        &mut err,
    )
    .unwrap_err();
    assert!(
        sheet_on_pdf.to_string().contains("--sheet"),
        "{sheet_on_pdf}"
    );
}

#[test]
fn doc_check_and_build_commands_work_and_reject_bad_inputs() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let valid_xml = tmp.path().join("ok.xml");
    let warned_xml = tmp.path().join("warn.xml");
    let bad_xml = tmp.path().join("bad.xml");
    std::fs::write(
        &valid_xml,
        "<document><paragraph>Hello</paragraph></document>",
    )
    .unwrap();
    std::fs::write(
        &warned_xml,
        "<document bogus=\"1\"><paragraph>Hello</paragraph></document>",
    )
    .unwrap();
    std::fs::write(&bad_xml, "<document><unknown/></document>").unwrap();

    // Check valid.
    let (mut out, mut err) = (Vec::new(), Vec::new());
    run_with_io(
        DocAction::Check {
            input: valid_xml.clone(),
        },
        &mut out,
        &mut err,
    )
    .unwrap();
    assert!(
        String::from_utf8(out)
            .unwrap()
            .contains("ok: <document> (0 warnings)")
    );
    assert!(err.is_empty());

    // Check with warning succeeds and prints warning to stderr.
    let (mut out, mut err) = (Vec::new(), Vec::new());
    run_with_io(DocAction::Check { input: warned_xml }, &mut out, &mut err).unwrap();
    assert!(String::from_utf8(out).unwrap().contains("1 warning"));
    assert!(
        String::from_utf8(err)
            .unwrap()
            .contains("warning [ignored]")
    );

    // Check invalid fails.
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert!(run_with_io(DocAction::Check { input: bad_xml }, &mut out, &mut err).is_err());

    // Build docx succeeds.
    let out_docx = tmp.path().join("report.docx");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    run_with_io(
        DocAction::Build {
            input: valid_xml.clone(),
            output: out_docx.clone(),
        },
        &mut out,
        &mut err,
    )
    .unwrap();
    assert!(out_docx.is_file());
    assert!(std::fs::read(&out_docx).unwrap().starts_with(b"PK"));

    // Export .pdf (Latin + Cyrillic offline renderer) and reject root/format mismatch.
    let out_pdf = tmp.path().join("report.pdf");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    run_with_io(
        DocAction::Build {
            input: valid_xml.clone(),
            output: out_pdf.clone(),
        },
        &mut out,
        &mut err,
    )
    .unwrap();
    assert!(out_pdf.is_file());
    assert!(std::fs::read(&out_pdf).unwrap().starts_with(b"%PDF-"));
    assert!(
        run_with_io(
            DocAction::Build {
                input: valid_xml,
                output: tmp.path().join("report.xlsx"),
            },
            &mut out,
            &mut err,
        )
        .is_err()
    );
}
