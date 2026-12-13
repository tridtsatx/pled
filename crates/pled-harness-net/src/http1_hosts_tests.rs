use super::*;

const NOW: i64 = 1_800_000_000;
const DAY: i64 = 24 * 60 * 60;

#[test]
fn a_stalled_host_is_remembered_for_a_day() {
    let mut hosts = Http1Hosts::default();
    assert!(hosts.note("API.Devin.ai", NOW));
    assert!(!hosts.note("api.devin.ai", NOW + 5), "already remembered");
    assert!(hosts.contains("api.devin.ai", NOW + DAY - 1));
    assert!(
        !hosts.contains("api.devin.ai", NOW + DAY + 5),
        "expired after the TTL"
    );
    assert!(!hosts.contains("openrouter.ai", NOW));
    assert_eq!(hosts.list(NOW), ["api.devin.ai"]);
    assert!(!hosts.note("", NOW));
}

#[test]
fn the_memory_is_capped_by_evicting_the_oldest() {
    let mut hosts = Http1Hosts::default();
    for i in 0..(MAX_HOSTS + 10) {
        hosts.note(&format!("h{i}.example"), NOW + i as i64);
    }
    let list = hosts.list(NOW + 100);
    assert_eq!(list.len(), MAX_HOSTS);
    assert!(!hosts.contains("h0.example", NOW + 100));
    assert!(hosts.contains(&format!("h{}.example", MAX_HOSTS + 9), NOW + 100));
}

#[test]
fn the_memory_survives_a_restart_and_drops_expired_entries() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("http1-hosts.json");
    let mut hosts = Http1Hosts::load(path.clone(), NOW);
    hosts.note("old.example", NOW - DAY + 10);
    hosts.note("api.devin.ai", NOW);

    let reloaded = Http1Hosts::load(path.clone(), NOW + 20);
    assert!(reloaded.contains("api.devin.ai", NOW + 20));
    assert!(!reloaded.contains("old.example", NOW + 20));

    std::fs::write(&path, "not json").unwrap();
    assert!(Http1Hosts::load(path, NOW).list(NOW).is_empty());
}

#[test]
fn only_an_http2_stall_switches_the_host() {
    let h1 = StallWatch {
        host: Some("stall-h1.example".to_string()),
        http2: false,
    };
    h1.stalled();
    assert!(!prefers_http1("stall-h1.example"));

    let h2 = StallWatch {
        host: Some("stall-h2.example".to_string()),
        http2: true,
    };
    h2.stalled();
    assert!(prefers_http1("stall-h2.example"));
    assert!(prefers_http1("STALL-H2.example"));
}
