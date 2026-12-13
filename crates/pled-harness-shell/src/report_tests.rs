use super::*;

#[test]
fn a_report_keeps_the_first_errors_and_cuts_long_text() {
    let report = Report::default();
    let long = "é".repeat(MAX_ERROR_TEXT);
    for _ in 0..MAX_REPORT_ERRORS + 3 {
        report.record(ShellErrorKind::InvalidOption, "grep", &long);
    }
    let errors = report.errors();
    assert_eq!(errors.len(), MAX_REPORT_ERRORS);
    assert!(errors[0].text.len() <= MAX_ERROR_TEXT);
    assert!(errors[0].text.chars().all(|c| c == 'é'));
}

#[test]
fn errors_are_classified_by_kind_and_through_a_builtin() {
    let denied = brush_core::Error::from(ErrorKind::DeniedByPolicy("rm".into(), "why".into()));
    assert_eq!(
        classify(&denied),
        Some((ShellErrorKind::DeniedByPolicy, "rm".to_string()))
    );
    let unimplemented = brush_core::Error::from(ErrorKind::Unimplemented("cd -@"));
    let wrapped = brush_core::Error::from(ErrorKind::BuiltinError(
        Box::new(unimplemented),
        "cd".into(),
    ));
    assert_eq!(
        classify(&wrapped),
        Some((ShellErrorKind::Unsupported, "cd -@".to_string()))
    );
    let other = brush_core::Error::from(ErrorKind::NotArray);
    assert_eq!(classify(&other), None);
}
