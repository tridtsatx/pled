use clap::Parser;

use super::{DocAction, run_with_io};
use crate::cli::{Cli, Command};

#[test]
fn clap_parses_doc_build_and_check() {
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

    // Reject .pdf and root/format mismatch.
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert!(
        run_with_io(
            DocAction::Build {
                input: valid_xml.clone(),
                output: tmp.path().join("report.pdf"),
            },
            &mut out,
            &mut err,
        )
        .is_err()
    );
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
