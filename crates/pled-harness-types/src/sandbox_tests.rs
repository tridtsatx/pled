use super::*;

fn policy(mode: SandboxMode) -> SandboxPolicy {
    SandboxPolicy {
        mode,
        ..SandboxPolicy::off(PathBuf::from("/p"), PathBuf::from("/t"))
    }
}

#[test]
fn only_strict_requires_the_os_layer() {
    assert!(policy(SandboxMode::Strict).os_sandbox_required());
    assert!(!policy(SandboxMode::Default).os_sandbox_required());
    assert!(!policy(SandboxMode::Off).os_sandbox_required());
}

#[test]
fn off_is_not_enforced_and_unrestricted() {
    let off = SandboxPolicy::off(PathBuf::from("/p"), PathBuf::from("/t"));
    assert!(!off.is_enforced());
    assert_eq!(off.network, NetworkPolicy::Full);
    assert_eq!(off.read_scope, ReadScope::Everywhere);
    assert!(policy(SandboxMode::Default).is_enforced());
    assert!(policy(SandboxMode::Strict).is_enforced());
}

#[test]
fn policy_survives_a_json_round_trip() {
    let mut p = policy(SandboxMode::Strict);
    p.network = NetworkPolicy::Allowlist(vec!["crates.io".to_owned(), "*.github.com".to_owned()]);
    p.read_scope = ReadScope::Listed;
    p.writable_roots = vec![PathBuf::from("/p")];
    let json = serde_json::to_string(&p).unwrap();
    assert!(json.contains("\"allowlist\""), "{json}");
    assert_eq!(serde_json::from_str::<SandboxPolicy>(&json).unwrap(), p);
}
