use super::*;

const DAY: u64 = TTL_SECS;

#[test]
fn a_token_counts_once_however_often_it_pings() {
    let mut t = Table::default();
    for i in 0..5 {
        t.record(1, 1000 + i).unwrap();
    }
    t.record(2, 1000).unwrap();
    assert_eq!(t.count(1010), 2);
}

#[test]
fn tokens_expire_after_24_hours() {
    let mut t = Table::default();
    t.record(1, 1000).unwrap();
    t.record(2, 1000 + DAY - 10).unwrap();
    assert_eq!(t.count(1000 + DAY - 1), 2);
    // The cached count holds for a minute; ask after it.
    assert_eq!(t.count(1000 + DAY + COUNT_CACHE_SECS), 1);
    assert_eq!(
        t.seen.len(),
        1,
        "the expired token is gone, not just uncounted"
    );
}

#[test]
fn the_count_is_cached_for_a_minute() {
    let mut t = Table::default();
    t.record(1, 1000).unwrap();
    assert_eq!(t.count(1000), 1);
    t.record(2, 1001).unwrap();
    assert_eq!(t.count(1030), 1);
    assert_eq!(t.count(1000 + COUNT_CACHE_SECS), 2);
}

#[test]
fn a_full_table_refuses_new_tokens_until_old_ones_expire() {
    let mut t = Table::default();
    for token in 0..MAX_TOKENS as u128 {
        t.seen.insert(token, 1000);
    }
    assert_eq!(t.record(u128::MAX, 1001), Err(Full));
    // A token already held still renews.
    assert_eq!(t.record(5, 1001), Ok(()));
    // Once the rest expired, the table prunes itself and takes new ones.
    assert_eq!(t.record(u128::MAX, 1000 + DAY), Ok(()));
    assert!(t.seen.len() < MAX_TOKENS);
}

#[test]
fn a_snapshot_round_trips_and_drops_expired_tokens() {
    let mut t = Table::default();
    t.record(7, 1000).unwrap();
    t.record(u128::MAX, 1000 + DAY).unwrap();
    let bytes = t.take_snapshot(1000 + DAY).unwrap();
    assert_eq!(bytes.len(), RECORD, "token 7 expired before the snapshot");
    assert!(
        t.take_snapshot(1000 + DAY).is_none(),
        "nothing changed since"
    );
    let mut loaded = Table::from_snapshot(&bytes, 1000 + DAY);
    assert_eq!(loaded.count(1000 + DAY), 1);
    assert_eq!(loaded.seen.get(&u128::MAX), Some(&(1000 + DAY)));
}

#[test]
fn a_damaged_snapshot_tail_is_ignored() {
    let mut t = Table::default();
    t.record(9, 1000).unwrap();
    let mut bytes = t.take_snapshot(1000).unwrap();
    bytes.extend_from_slice(&[1, 2, 3]);
    assert_eq!(Table::from_snapshot(&bytes, 1000).seen.len(), 1);
    assert!(Table::from_snapshot(&[], 1000).seen.is_empty());
}
