use super::*;
use crate::testkit::{Fixture, config};
use crate::windows::token::Token;

fn entries(path: &Path, token: &Token) -> usize {
    let file = open(path, false).unwrap().unwrap();
    let dacl = Dacl::read(&file).unwrap();
    (0..dacl.len())
        .filter(|&i| dacl.belongs_to(i, &token.capability).unwrap())
        .count()
}

#[test]
fn revocation_keeps_other_launches_and_the_users_access() {
    let fx = Fixture::new();
    let policy = fx.resolve(&config("strict")).policy;
    let a = Token::new().unwrap();
    let b = Token::new().unwrap();
    let secret = fx.home.join(".ssh");
    let first = Grants::apply(&policy, &a).unwrap();
    let second = Grants::apply(&policy, &b).unwrap();
    assert!(entries(&fx.proj, &a) > 0);
    assert!(entries(&secret, &a) > 0);
    assert_eq!(entries(&fx.outside, &a), 0);
    drop(first);
    assert_eq!(entries(&fx.proj, &a), 0);
    assert_eq!(entries(&secret, &a), 0);
    assert!(entries(&fx.proj, &b) > 0);
    assert!(entries(&secret, &b) > 0);
    drop(second);
    assert_eq!(entries(&fx.proj, &b), 0);
    assert_eq!(entries(&secret, &b), 0);
    std::fs::write(fx.proj.join("after"), "owner").unwrap();
    assert_eq!(std::fs::read(secret.join("id_rsa")).unwrap(), b"KEY");
}

#[test]
fn an_existing_read_grant_needs_no_duplicate_ace() {
    let fx = Fixture::new();
    let mut policy = fx.resolve(&config("strict")).policy;
    let token = Token::new().unwrap();
    let path = fx.home.join("work");
    // Temp may already grant Users read access. Seed an explicit grant so
    // the second lease must preserve it regardless of the parent directory.
    let mut first = Grants::apply(&policy, &token).unwrap();
    first.add(&path, READ, false, true).unwrap();
    policy.read_only_roots.push(path.clone());
    // Only the read root is left: no second grant should be installed or revoked.
    policy.writable_roots.clear();
    policy.denied_read.clear();
    policy.denied_write.clear();
    let again = Grants::apply(&policy, &token).unwrap();
    assert!(again.files.is_empty());
    drop(again);
    assert_eq!(entries(&path, &token), 1);
    drop(first);
    assert_eq!(entries(&path, &token), 0);
}

#[test]
fn a_hard_link_is_refused_and_prior_changes_rolled_back() {
    let fx = Fixture::new();
    let mut policy = fx.resolve(&config("default")).policy;
    let token = Token::new().unwrap();
    let link = fx.proj.join("alias");
    let outside = fx.outside.join("data.txt");
    std::fs::hard_link(&outside, &link).unwrap();
    policy.denied_read.push(link);
    assert!(Grants::apply(&policy, &token).is_err());
    assert_eq!(entries(&fx.proj, &token), 0);
    assert!(!fx.home.join(".aws").exists());
    assert_eq!(std::fs::read(&outside).unwrap(), b"data");
}
