use std::path::PathBuf;

use pled_harness_types::{SandboxConsentRequest, SandboxMode};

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
fn deny_hides_only_the_reviewed_sha() {
    let mut s = status();
    s.pending_consent = Some(pending());
    assert!(consent_dismissed(&s, Some("abc")));
    assert!(!consent_dismissed(&s, Some("other")));
}

#[test]
fn strict_degraded_says_commands_are_refused() {
    let mut s = status();
    s.degraded = Some(SandboxDegraded {
        reason: "nested".into(),
        commands_refused: true,
    });
    assert!(status_lines(&s).join("\n").contains("refused"));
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
