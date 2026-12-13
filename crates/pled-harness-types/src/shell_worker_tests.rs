use super::*;

#[test]
fn risk_names_round_trip() {
    for risk in [
        RiskLevel::Safe,
        RiskLevel::Low,
        RiskLevel::Confirm,
        RiskLevel::Catastrophic,
    ] {
        assert_eq!(parse_risk(risk_name(risk)), Some(risk));
    }
    assert_eq!(parse_risk("high"), None);
}

#[test]
fn a_report_round_trips_and_bad_content_is_empty() {
    let errors = vec![ReportedError {
        kind: ShellErrorKind::CommandNotFound,
        subject: "pyhton".into(),
        text: "pyhton: command not found".into(),
        suggestions: vec!["python".into()],
    }];
    assert_eq!(parse_report(&render_report(&errors)), errors);
    assert_eq!(parse_report("not json"), Vec::new());
}
