use pled_harness_types::SandboxNetwork;

use super::*;
use crate::consent::ConsentStore;
use crate::testkit::{Fixture, config};

#[test]
fn a_quiet_session_needs_no_attention() {
    let fx = Fixture::new();
    let status = sandbox_status(&fx.resolve(&config("default")), None);
    assert_eq!(status.mode, SandboxMode::Default);
    assert_eq!(status.project_root, fx.proj);
    assert!(!status.needs_attention());
    assert!(!status.consent_approved);
}

#[test]
fn an_unavailable_os_layer_is_degraded_in_default_and_refusing_in_strict() {
    let fx = Fixture::new();
    let os = OsSandboxStatus::unavailable("bwrap: no permissions to create a new namespace");
    let default = sandbox_status(&fx.resolve(&config("default")), Some(&os));
    let degraded = default.degraded.expect("degraded");
    assert!(!degraded.commands_refused);
    assert!(degraded.reason.contains("namespace"));

    let strict = sandbox_status(&fx.resolve(&config("strict")), Some(&os));
    assert!(strict.degraded.expect("degraded").commands_refused);

    let off = sandbox_status(&fx.resolve(&config("off")), Some(&os));
    assert!(off.degraded.is_none(), "nothing to degrade when off");
    let ok = sandbox_status(
        &fx.resolve(&config("strict")),
        Some(&OsSandboxStatus::Available),
    );
    assert!(ok.degraded.is_none());
}

#[test]
fn every_requested_grant_reaches_the_client_or_is_explicitly_ignored() {
    let fx = Fixture::new();
    let mut cfg = config("strict");
    cfg.network = SandboxNetwork::Allowlist;
    for n in [8, 9, 64, 65, 256, 257] {
        let entries = |prefix: &str| {
            (0..n)
                .map(|i| format!("'{prefix}{i}.test'"))
                .collect::<Vec<_>>()
                .join(",")
        };
        fx.write_project_file(&format!(
            "allow_read = [{}]\nallow_write = [{}]\nnetwork_allow = [{}]",
            entries("r"),
            entries("w"),
            entries("host")
        ));
        let resolved = fx.resolve(&cfg);
        let status = sandbox_status(&resolved, None);
        let shown = status.pending_consent.unwrap();
        let count = n.min(256);
        assert_eq!(shown.allow_read.len(), count);
        assert_eq!(shown.allow_write.len(), count);
        assert_eq!(shown.network_allow.len(), count);
        let last = count - 1;
        assert_eq!(
            shown.allow_read[last],
            fx.proj.join(format!("r{last}.test"))
        );
        assert_eq!(
            shown.allow_write[last],
            fx.proj.join(format!("w{last}.test"))
        );
        assert_eq!(shown.network_allow[last], format!("host{last}.test"));
        assert_eq!(status.warnings.len(), if n > 256 { 3 } else { 0 });
        if n > 256 {
            assert!(status.warnings.iter().all(|w| w.contains("256")));
        }
        let mut store = ConsentStore::default();
        resolved.pending_consent.unwrap().approve_in(&mut store);
        let approved = fx.resolve_with(&cfg, &store, &fx.env());
        assert_eq!(
            approved.policy.network,
            pled_harness_types::NetworkPolicy::Allowlist(shown.network_allow)
        );
    }
}

#[test]
fn truncation_is_visible_even_after_a_flood_of_bad_entries() {
    let fx = Fixture::new();
    let invalid = "'$BAD',".repeat(90);
    fx.write_project_file(&format!(
        "deny_read = [{invalid}]\nallow_write = [{}]",
        "'../outside',".repeat(257)
    ));
    let status = sandbox_status(&fx.resolve(&config("strict")), None);
    assert!(status.warnings[0].contains("allow_write"));
    assert!(status.warnings[0].contains("256"));
    assert!(status.warnings.last().unwrap().contains("more"));
}

#[test]
fn a_preview_that_cannot_be_transferred_has_no_approval_token() {
    let fx = Fixture::new();
    fx.write_project_file("allow_write = ['../outside']");
    let mut resolved = fx.resolve(&config("strict"));
    resolved
        .pending_consent
        .as_mut()
        .unwrap()
        .allow_write
        .push(fx.outside.join("x".repeat(4097)));
    let status = sandbox_status(&resolved, None);
    assert!(status.pending_consent.is_none());
    assert!(
        status
            .warnings
            .iter()
            .any(|w| w.contains("cannot be approved"))
    );
}

#[test]
fn an_approved_project_file_is_reported_approved() {
    let fx = Fixture::new();
    fx.write_project_file("allow_write = [\"~/work\"]\n");
    let first = fx.resolve(&config("default"));
    let mut store = ConsentStore::default();
    first
        .pending_consent
        .expect("pending")
        .approve_in(&mut store);
    let again = fx.resolve_with(&config("default"), &store, &fx.env());
    let status = sandbox_status(&again, None);
    assert!(status.consent_approved && status.pending_consent.is_none());
}
