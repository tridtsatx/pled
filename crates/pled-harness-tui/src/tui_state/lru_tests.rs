use super::*;

#[test]
fn the_entry_cap_drops_the_least_recently_used() {
    let mut lru: Lru<u32, &str> = Lru::new(2, 1000);
    lru.insert(1, "a", 1);
    lru.insert(2, "b", 1);
    assert_eq!(lru.get(&1), Some(&"a")); // 1 is now the newest
    lru.insert(3, "c", 1);
    assert!(lru.contains(&1) && lru.contains(&3));
    assert!(!lru.contains(&2));
    assert_eq!(lru.len(), 2);
}

#[test]
fn the_byte_cap_holds_and_the_newest_always_stays() {
    let mut lru: Lru<u32, ()> = Lru::new(10, 100);
    lru.insert(1, (), 60);
    lru.insert(2, (), 60);
    assert!(!lru.contains(&1));
    assert_eq!(lru.bytes(), 60);
    lru.insert(3, (), 500);
    assert!(
        lru.contains(&3),
        "an entry over the cap on its own still stays"
    );
    assert_eq!((lru.len(), lru.bytes()), (1, 500));
}

#[test]
fn replacing_and_removing_keep_the_byte_count() {
    let mut lru: Lru<u32, u8> = Lru::new(10, 1000);
    lru.insert(1, 1, 10);
    lru.insert(1, 2, 30);
    assert_eq!((lru.len(), lru.bytes()), (1, 30));
    assert_eq!(lru.remove(&1), Some(2));
    assert_eq!((lru.len(), lru.bytes()), (0, 0));
    lru.insert(4, 4, 7);
    lru.clear();
    assert!(lru.is_empty());
    assert_eq!(lru.bytes(), 0);
}
