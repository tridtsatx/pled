//! `export` and `check`: the template a translator starts from and the verdict on the file.

use pled_harness_i18n::catalog::{message_variables, raw_entries};
use pled_harness_i18n::template::{check, english_variables, export, translation_text};

#[test]
fn the_english_template_holds_every_key_with_its_text() {
    let text = export("en", None);
    let exported = message_variables(&text);
    assert_eq!(exported, english_variables());
    assert!(text.contains("common-reset = Reset"));
}

#[test]
fn a_new_language_template_is_all_english_commented_out() {
    let text = export("fr", Some(""));
    assert!(
        message_variables(&text).is_empty(),
        "a fresh template defines nothing"
    );
    assert!(
        text.contains("# common-reset = Reset"),
        "English text stays visible to translate"
    );
    // Uncommenting one line is the whole job.
    let one = text.replace("# common-reset = Reset", "common-reset = Réinitialiser");
    assert_eq!(message_variables(&one).len(), 1);
}

#[test]
fn an_existing_language_keeps_its_text_and_comments_out_what_it_lacks() {
    let ru = translation_text("ru", None).expect("ru is embedded");
    let text = export("ru", Some(&ru));
    assert!(text.contains("common-reset = Сбросить"));
    let defined = message_variables(&text);
    assert_eq!(defined.len(), message_variables(&ru).len());
    // A Russian file that lacks a message gets it back as commented English.
    let partial = "common-reset = Сбросить\n";
    let text = export("ru", Some(partial));
    assert!(text.contains("common-reset = Сбросить"));
    assert!(text.contains("# common-apply = Apply"));
}

#[test]
fn check_reports_missing_unused_and_changed_placeables() {
    let source = "common-reset = Reset\nno-such-id = x\ntui-footer-hint-search = search\n";
    let report = check(source);
    assert!(report.unused.contains(&"no-such-id".to_owned()));
    assert!(report.missing.contains(&"common-apply".to_owned()));
    assert!(!report.missing.contains(&"common-reset".to_owned()));
    let (id, english, found) = report.mismatched.first().expect("a mismatch").clone();
    assert_eq!(id, "tui-footer-hint-search");
    assert_eq!((english, found), (vec!["key".to_owned()], vec![]));
    assert!(!report.is_clean());
}

#[test]
fn check_accepts_a_partial_file_and_flags_a_syntax_error() {
    let report = check("common-reset = Réinitialiser\n");
    assert!(
        report.is_clean(),
        "missing messages alone are fine: {report:?}"
    );
    assert!(!report.missing.is_empty());
    let broken = check("this is ( not fluent\n");
    assert!(broken.syntax_errors > 0 && !broken.is_clean());
}

#[test]
fn raw_entries_keep_comments_and_continuation_lines() {
    let source = "## group\n\n# a note\nkey-one = line\n    more\n\nkey-two = x\n";
    let entries = raw_entries(source);
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].id, "key-one");
    assert_eq!(entries[0].text, "# a note\nkey-one = line\n    more");
    assert_eq!(entries[1].text, "key-two = x");
}
