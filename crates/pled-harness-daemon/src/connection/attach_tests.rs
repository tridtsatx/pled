//! Idempotent attachment identity.

use super::*;

#[test]
fn deterministic_attach_session_id_depends_on_both_unambiguously() {
    let first = idempotent_session_id(&ClientId::new("a"), "b-c");
    let second = idempotent_session_id(&ClientId::new("a-b"), "c");

    assert_ne!(first, second);
    assert_eq!(first, idempotent_session_id(&ClientId::new("a"), "b-c"));
}
