use std::collections::HashMap;

use pled_harness_store::economy::EconomySamples;

use super::*;

#[test]
fn medians_and_think_time_share() {
    let stats = Stats::from_samples(EconomySamples {
        requests_per_turn: HashMap::from([
            ("p/m".into(), vec![3, 12, 7]),
            ("other/m".into(), vec![35, 40, 100]),
            ("p/new".into(), vec![100, 200]),
        ]),
        think_ms: vec![10_000, 400_000, 30_000, 900_000],
        subagents: HashMap::from([(
            "p/m".to_string(),
            vec![(600_000, 30), (60_000, 4), (120_000, 9)],
        )]),
    });
    assert_eq!(stats.requests_per_turn("p/m"), Some(7));
    assert_eq!(stats.requests_per_turn("other/m"), Some(40));
    assert_eq!(stats.requests_per_turn("p/new"), None);
    assert_eq!(stats.requests_per_turn("new/m"), None);
    assert_eq!(stats.p_think_longer(300), Some(0.5));
    assert_eq!(stats.subagent_secs("p/m"), &[60, 120, 600]);
    assert_eq!(stats.subagent_requests("p/m"), Some(9));
    assert!(stats.subagent_secs("other").is_empty());
    assert_eq!(Stats::default().p_think_longer(300), None);
    let sparse = Stats::from_samples(EconomySamples {
        subagents: HashMap::from([("p/m".into(), vec![(45_000, 99)])]),
        ..Default::default()
    });
    assert_eq!(sparse.subagent_requests("p/m"), None);
}
