//! Release and reattachment invariants for individual lease identities.

use pled_harness_types::SessionId;

use super::{LeaseKind, SessionLeases};

#[test]
fn a_release_only_drops_the_lease_it_names() {
    let leases = SessionLeases::default();
    let session = SessionId::new("lease-generations");
    let other = SessionId::new("lease-other");

    let first = leases.acquire(&session, LeaseKind::Attach);
    let second = leases.acquire(&session, LeaseKind::Attach);
    let request = leases.acquire(&session, LeaseKind::Request);
    let foreign = leases.acquire(&other, LeaseKind::Attach);

    assert!(leases.holds(&session));
    assert!(!leases.release(&request));
    assert!(!leases.is_candidate(&session));
    assert!(!leases.release(&first));
    assert!(!leases.is_candidate(&session));
    assert_eq!(leases.count(&session, LeaseKind::Attach), 1);

    assert!(!leases.release(&request));
    assert!(leases.release(&second));
    assert!(!leases.holds(&session));
    assert!(leases.is_candidate(&session));

    let reattached = leases.acquire(&session, LeaseKind::Attach);
    assert!(!leases.is_candidate(&session));
    assert!(leases.release(&reattached));
    assert!(leases.is_candidate(&session));
    assert!(!leases.release(&reattached));

    assert!(leases.holds(&other));
    assert!(leases.release(&foreign));
    assert!(leases.is_candidate(&other));
}
