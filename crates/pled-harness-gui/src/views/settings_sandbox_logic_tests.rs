use std::path::PathBuf;

use pled_harness_types::{
    NetworkPolicy, SandboxConsentRequest, SandboxDegraded, SandboxMode, SandboxStatus,
};

use super::*;

fn status() -> SandboxStatus {
    SandboxStatus {
        mode: SandboxMode::Strict,
        network: NetworkPolicy::Blocked,
        project_root: PathBuf::from("/p"),
        pending_consent: Some(SandboxConsentRequest {
            project_root: PathBuf::from("/p"),
            file: PathBuf::from("/p/.pled/sandbox.toml"),
            sha256: "abc".into(),
            allow_read: vec![],
            allow_write: (0..12).map(|n| PathBuf::from(format!("/w{n}"))).collect(),
            network_allow: vec!["crates.io".into()],
        }),
        consent_approved: false,
        degraded: Some(SandboxDegraded {
            reason: "nested user namespaces".into(),
            commands_refused: true,
        }),
        warnings: (0..9).map(|n| format!("w{n}")).collect(),
    }
}

#[test]
fn the_page_shows_banner_consent_lists_and_all_limit_warnings() {
    let mut status = status();
    status
        .warnings
        .push("allow_write: ignored entries after 256".into());
    let model = page_model(&status, None);
    assert_eq!(model.summary, "strict · network off");
    assert!(
        model
            .degraded
            .as_deref()
            .unwrap()
            .contains("commands are refused")
    );
    let consent = model.consent.expect("prompt");
    assert_eq!(consent.sha256, "abc");
    let titles: Vec<_> = consent.lists.iter().map(|l| l.title.as_str()).collect();
    assert_eq!(
        titles,
        ["Write", "Network hosts"],
        "empty lists are omitted"
    );
    assert_eq!(consent.lists[0].rows.len(), 12);
    assert!(consent.lists[0].rows[11].contains("/w11"));
    assert_eq!(model.warnings.last(), status.warnings.last());
}

#[test]
fn all_three_lists_include_the_last_grant_before_approval() {
    for count in [8, 9, 64, 65, 256] {
        let mut s = status();
        let request = s.pending_consent.as_mut().unwrap();
        request.allow_read = (1..=count).map(|i| format!("/read/{i}").into()).collect();
        request.allow_write = (1..=count).map(|i| format!("/write/{i}").into()).collect();
        request.network_allow = (1..=count).map(|i| format!("host{i}.test")).collect();
        let consent = page_model(&s, None).consent.unwrap();
        assert_eq!(consent.lists.len(), 3);
        for list in consent.lists {
            assert_eq!(list.rows.len(), count);
            assert!(list.rows.last().unwrap().contains(&count.to_string()));
        }
    }
}

#[test]
fn deny_hides_the_prompt_for_that_sha_only() {
    assert!(page_model(&status(), Some("abc")).consent.is_none());
    assert!(page_model(&status(), Some("other")).consent.is_some());
}

#[test]
fn an_approved_file_offers_revoke() {
    let mut s = status();
    s.pending_consent = None;
    s.consent_approved = true;
    let model = page_model(&s, None);
    assert!(model.approved && model.consent.is_none());
}
