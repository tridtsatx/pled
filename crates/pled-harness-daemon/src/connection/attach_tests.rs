//! Idempotent attachment identity.

use super::*;

#[test]
fn deterministic_attach_session_id_depends_on_both_unambiguously() {
    let first = idempotent_session_id(&ClientId::new("a"), "b-c");
    let second = idempotent_session_id(&ClientId::new("a-b"), "c");

    assert_ne!(first, second);
    assert_eq!(first, idempotent_session_id(&ClientId::new("a"), "b-c"));
}

#[test]
fn idempotent_session_id_is_hex_and_never_interpolates_traversal() {
    let id = idempotent_session_id(&ClientId::new("../../etc"), "../passwd");
    let raw = id.as_str();
    let hex = raw.strip_prefix("pled-attach-").expect("prefix");
    assert_eq!(hex.len(), 64);
    assert!(hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
    assert!(!raw.contains("..") && !raw.contains('/') && !raw.contains("passwd"));
}

#[test]
fn local_tcp_cwd_allows_existing_non_secret_dir_and_rejects_root_missing_and_secrets() {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("project");
    let secret = tmp.path().join(".ssh");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(&secret).unwrap();

    assert!(validate_local_tcp_cwd(&project).is_ok());
    assert!(validate_local_tcp_cwd(std::path::Path::new("/")).is_err());
    assert!(validate_local_tcp_cwd(std::path::Path::new("")).is_err());
    assert!(validate_local_tcp_cwd(&secret).is_err());
    assert!(validate_local_tcp_cwd(&tmp.path().join("missing")).is_err());
}
