use std::path::PathBuf;

use pled_harness_types::SandboxConsentRequest;

use super::*;

fn status() -> SandboxStatus {
    SandboxStatus {
        mode: SandboxMode::Default,
        network: NetworkPolicy::Full,
        project_root: PathBuf::from("/p"),
        pending_consent: None,
        consent_approved: false,
        degraded: None,
        warnings: Vec::new(),
    }
}

fn pending() -> SandboxConsentRequest {
    SandboxConsentRequest {
        project_root: PathBuf::from("/p"),
        file: PathBuf::from("/p/.pled/sandbox.toml"),
        sha256: "abc".into(),
        allow_read: vec![PathBuf::from("/r")],
        allow_write: vec![PathBuf::from("/w1"), PathBuf::from("/w2")],
        network_allow: vec!["crates.io".into()],
    }
}

#[test]
fn a_quiet_status_has_no_notice() {
    assert_eq!(notice_line(&status(), None), None);
}

#[test]
fn off_mode_never_nags() {
    let mut s = status();
    s.mode = SandboxMode::Off;
    s.pending_consent = Some(pending());
    s.warnings = vec!["w".into()];
    assert_eq!(notice_line(&s, None), None);
}

#[test]
fn pending_consent_beats_degraded_and_deny_hides_only_that_sha() {
    let mut s = status();
    s.pending_consent = Some(pending());
    s.degraded = Some(SandboxDegraded {
        reason: "no bwrap".into(),
        commands_refused: false,
    });
    assert!(notice_line(&s, None).unwrap().contains("/sandbox approve"));
    assert!(consent_dismissed(&s, Some("abc")));
    assert!(!consent_dismissed(&s, Some("other")));
    let after_deny = notice_line(&s, Some("abc")).unwrap();
    assert!(after_deny.contains("no bwrap") && after_deny.contains("unconfined"));
    assert!(
        notice_line(&s, Some("other"))
            .unwrap()
            .contains("/sandbox approve")
    );
}

#[test]
fn strict_degraded_says_commands_are_refused_and_warnings_are_counted() {
    let mut s = status();
    s.degraded = Some(SandboxDegraded {
        reason: "nested".into(),
        commands_refused: true,
    });
    assert!(notice_line(&s, None).unwrap().contains("refused"));
    s.degraded = None;
    s.warnings = vec!["a".into(), "b".into()];
    let warning = notice_line(&s, None).unwrap();
    assert!(warning.contains("2 warnings") && warning.contains("/sandbox status"));
}

#[test]
fn status_lines_cover_consent_degraded_and_warnings() {
    let mut s = status();
    s.network = NetworkPolicy::Allowlist(vec!["a.com".into()]);
    s.pending_consent = Some(pending());
    s.warnings = vec!["bad entry".into()];
    s.degraded = Some(SandboxDegraded {
        reason: "x".into(),
        commands_refused: false,
    });
    let text = status_lines(&s).join("\n");
    assert!(
        text.contains("sandbox default") && text.contains("1 host"),
        "{text}"
    );
    for grant in ["/r", "/w1", "/w2", "crates.io"] {
        assert!(text.contains(grant), "{text}");
    }
    assert!(
        text.contains("OS sandbox unavailable") && text.contains("warning: bad entry"),
        "{text}"
    );
    s.pending_consent = None;
    s.consent_approved = true;
    assert!(status_lines(&s).join("\n").contains("approved"));
}

#[test]
fn the_approval_instruction_follows_the_last_visible_grant() {
    let mut s = status();
    let mut request = pending();
    request.allow_write = (0..256).map(|i| format!("/path/{i}").into()).collect();
    request.allow_read = vec!["/one\n/two".into()];
    s.pending_consent = Some(request);
    let text = status_lines(&s).join("\n");
    assert!(text.contains(r"/one\n/two"));
    assert!(text.find("/path/255").unwrap() < text.find("/sandbox approve").unwrap());
    assert!(text.find("crates.io").unwrap() < text.find("/sandbox approve").unwrap());
}
