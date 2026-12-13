use pled_harness_i18n::template::CheckReport;

use super::*;

fn text_of(report: &CheckReport) -> String {
    let mut out = Vec::new();
    write_report(&mut out, "fr.ftl", report).expect("write");
    String::from_utf8(out).expect("utf8")
}

#[test]
fn a_clean_report_says_so_and_lists_nothing() {
    let report = CheckReport {
        total: 10,
        ..CheckReport::default()
    };
    let text = text_of(&report);
    assert!(
        text.contains("fr.ftl against English (10 messages)"),
        "{text}"
    );
    assert!(text.contains("consistent with English"), "{text}");
}

#[test]
fn findings_come_with_their_ids_and_the_right_plural() {
    let report = CheckReport {
        total: 10,
        missing: vec!["a-b".into()],
        unused: vec!["x-y".into(), "z".into()],
        mismatched: vec![("m".into(), vec!["count".into()], vec![])],
        ..CheckReport::default()
    };
    let text = text_of(&report);
    assert!(text.contains("1 message is missing"), "{text}");
    assert!(
        text.contains("2 messages do not exist in English"),
        "{text}"
    );
    assert!(
        text.contains("m: English uses $count, the file uses none"),
        "{text}"
    );
    assert!(!text.contains("consistent with English"), "{text}");
}

#[test]
fn check_fails_on_a_typo_and_passes_a_partial_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let partial = dir.path().join("fr.ftl");
    std::fs::write(&partial, "common-reset = Réinitialiser\n").expect("write");
    assert!(check(&partial, &mut Vec::new()).is_ok());
    let typo = dir.path().join("de.ftl");
    std::fs::write(&typo, "common-resett = Zurücksetzen\n").expect("write");
    assert!(check(&typo, &mut Vec::new()).is_err());
}

#[test]
fn list_names_the_built_in_languages() {
    let mut out = Vec::new();
    list(&mut out, "auto", Path::new("/nonexistent/locales")).expect("list");
    let text = String::from_utf8(out).expect("utf8");
    assert!(
        text.contains("English") && text.contains("Русский"),
        "{text}"
    );
}
