use super::*;

fn error(kind: ShellErrorKind, subject: &str, suggestions: &[&str]) -> ReportedError {
    ReportedError {
        kind,
        subject: subject.to_string(),
        text: String::new(),
        suggestions: suggestions.iter().map(|s| (*s).to_string()).collect(),
    }
}

#[test]
fn the_ceiling_is_the_cleared_level_or_what_the_mode_runs_unasked() {
    assert_eq!(risk_ceiling(Mode::Build, RiskLevel::Safe), RiskLevel::Safe);
    assert_eq!(
        risk_ceiling(Mode::Build, RiskLevel::Confirm),
        RiskLevel::Confirm
    );
    assert_eq!(risk_ceiling(Mode::Auto, RiskLevel::Safe), RiskLevel::Low);
    assert_eq!(risk_ceiling(Mode::Plan, RiskLevel::Safe), RiskLevel::Safe);
    assert_eq!(
        risk_ceiling(Mode::Bypass, RiskLevel::Low),
        RiskLevel::Confirm
    );
    // Only a call cleared for it may destroy what the rules protect.
    assert_eq!(
        risk_ceiling(Mode::Bypass, RiskLevel::Catastrophic),
        RiskLevel::Catastrophic
    );
}

#[test]
fn one_hint_per_kind_in_order() {
    let errors = [
        error(ShellErrorKind::CommandNotFound, "pyhton", &["python"]),
        error(ShellErrorKind::DeniedByPolicy, "rm", &[]),
        error(ShellErrorKind::CommandNotFound, "gerp", &["grep"]),
    ];
    let text = hints(&errors).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");
    assert_eq!(
        lines[0],
        "Hint: `pyhton` was not found; did you mean `python`?"
    );
    assert!(lines[1].contains("refused `rm`"), "{text}");
    assert_eq!(hints(&[]), None);
}
