use super::*;

#[test]
fn claim_throttles_per_provider() {
    let mut map = HashMap::new();
    let t0 = Instant::now();
    let min = Duration::from_secs(60);
    assert!(claim(&mut map, "opencode-go", t0, min));
    assert!(!claim(
        &mut map,
        "opencode-go",
        t0 + Duration::from_secs(59),
        min
    ));
    assert!(
        claim(&mut map, "openai", t0, min),
        "other providers are independent"
    );
    assert!(claim(&mut map, "opencode-go", t0 + min, min));
}

#[test]
fn claim_keeps_the_map_bounded() {
    let mut map = HashMap::new();
    let t0 = Instant::now();
    for i in 0..(MAX_TRACKED + 5) {
        let at = t0 + Duration::from_millis(i as u64);
        assert!(claim(
            &mut map,
            &format!("p{i}"),
            at,
            Duration::from_secs(1)
        ));
    }
    assert_eq!(map.len(), MAX_TRACKED);
    assert!(!map.contains_key("p0"), "the oldest entry goes first");
}
