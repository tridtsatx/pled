use super::*;

#[test]
fn last_report_wins_and_reason_is_exposed() {
    report_os_sandbox(OsSandboxStatus::unavailable("no bwrap"));
    let status = os_sandbox_status().expect("reported");
    assert!(!status.is_available());
    assert_eq!(status.reason(), Some("no bwrap"));

    report_os_sandbox(OsSandboxStatus::Available);
    let status = os_sandbox_status().expect("reported");
    assert!(status.is_available());
    assert_eq!(status.reason(), None);
}
