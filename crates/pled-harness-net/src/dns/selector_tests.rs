use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pled_harness_types::{DnsMode, DnsProtocol};

use super::*;
use crate::dns::candidates::{Candidate, Refused};
use crate::dns::identity_wire::Identity;

const NOW: i64 = 1_800_000_000;

#[derive(Clone)]
enum Answer {
    Ips(Vec<IpAddr>),
    NoRecords,
    Fail,
}

#[derive(Default)]
struct Fake {
    probes: HashMap<String, Result<Duration, String>>,
    identities: HashMap<String, Identity>,
    answers: Mutex<HashMap<String, Answer>>,
    probe_calls: AtomicUsize,
    system_calls: AtomicUsize,
    lookups: Mutex<Vec<String>>,
}

impl Backend for Arc<Fake> {
    async fn probe(&self, candidate: &Candidate) -> Result<Duration, String> {
        self.probe_calls.fetch_add(1, Ordering::SeqCst);
        self.probes
            .get(&candidate.id)
            .cloned()
            .unwrap_or_else(|| Err("unreachable".to_string()))
    }

    async fn identity(&self, candidate: &Candidate) -> Identity {
        self.identities
            .get(&candidate.id)
            .cloned()
            .unwrap_or(Identity::NoAnswer)
    }

    async fn lookup(&self, candidate: &Candidate, _name: &str) -> Result<Vec<IpAddr>, LookupError> {
        self.lookups.lock().unwrap().push(candidate.id.clone());
        match self.answers.lock().unwrap().get(&candidate.id).cloned() {
            Some(Answer::Ips(ips)) => Ok(ips),
            Some(Answer::NoRecords) => Err(LookupError::NoRecords),
            Some(Answer::Fail) | None => Err(LookupError::Failed("timed out".to_string())),
        }
    }

    async fn system_lookup(&self, _name: &str) -> Result<Vec<IpAddr>, String> {
        self.system_calls.fetch_add(1, Ordering::SeqCst);
        Ok(vec![ip(9)])
    }

    fn retain(&self, _keep: Option<&str>) {}
}

fn ip(last: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(192, 0, 2, last))
}

fn candidate(id: &str) -> Candidate {
    Candidate {
        id: id.to_string(),
        name: id.to_string(),
        protocol: DnsProtocol::Doh,
        host: format!("{id}.example"),
        port: 443,
        path: "/dns-query".to_string(),
        ips: vec![ip(1)],
    }
}

fn fake(probes: &[(&str, Result<u64, &str>)]) -> Arc<Fake> {
    let mut fake = Fake::default();
    for (id, result) in probes {
        fake.probes.insert(
            id.to_string(),
            result.map(Duration::from_millis).map_err(|e| e.to_string()),
        );
    }
    Arc::new(fake)
}

fn selector(fake: &Arc<Fake>, path: Option<std::path::PathBuf>) -> Selector<Arc<Fake>> {
    Selector::new(Arc::clone(fake), path, Box::new(|| {}))
}

fn configure(sel: &Selector<Arc<Fake>>, ids: &[&str], now: i64) -> bool {
    let candidates: Vec<Candidate> = ids.iter().map(|id| candidate(id)).collect();
    let fp = crate::dns::candidates::fingerprint(&candidates, pled_harness_types::IpFamily::Auto);
    sel.configure(DnsMode::Auto, candidates, Vec::new(), fp, now)
}

#[tokio::test]
async fn measurement_picks_the_fastest_and_ranks_failures_last() {
    let fake = fake(&[("a", Ok(30)), ("b", Ok(10)), ("c", Err("refused"))]);
    let sel = selector(&fake, None);
    assert!(configure(&sel, &["a", "b", "c"], NOW));
    sel.ensure_measured(NOW).await;

    let status = sel.status();
    let order: Vec<&str> = status.candidates.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(order, ["b", "a", "c"]);
    assert_eq!(status.active.as_ref().map(|a| a.id.as_str()), Some("b"));
    assert_eq!(status.active.and_then(|a| a.latency_ms), Some(10));
    assert_eq!(status.candidates[2].error.as_deref(), Some("refused"));
    assert!(status.fallback_warning.is_none());
    assert!(!status.measuring);
    assert_eq!(status.measured_at, Some(NOW));

    // A second ensure does not probe again.
    sel.ensure_measured(NOW + 10).await;
    assert_eq!(fake.probe_calls.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn lookups_use_the_pick_and_fail_over_to_the_next() {
    let fake = fake(&[("a", Ok(5)), ("b", Ok(20))]);
    fake.answers
        .lock()
        .unwrap()
        .insert("a".into(), Answer::Fail);
    fake.answers
        .lock()
        .unwrap()
        .insert("b".into(), Answer::Ips(vec![ip(2)]));
    let sel = selector(&fake, None);
    configure(&sel, &["a", "b"], NOW);

    assert_eq!(sel.lookup("api.example.com", NOW).await, Ok(vec![ip(2)]));
    assert_eq!(*fake.lookups.lock().unwrap(), ["a", "b"]);
    let status = sel.status();
    assert_eq!(status.active.map(|a| a.id), Some("b".to_string()));
    assert_eq!(status.candidates.last().map(|c| c.id.as_str()), Some("a"));

    // The failed one is not asked again.
    fake.lookups.lock().unwrap().clear();
    sel.lookup("api.example.com", NOW).await.unwrap();
    assert_eq!(*fake.lookups.lock().unwrap(), ["b"]);
    assert_eq!(fake.system_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_name_public_dns_does_not_know_goes_to_the_system_resolver() {
    let fake = fake(&[("a", Ok(5))]);
    fake.answers
        .lock()
        .unwrap()
        .insert("a".into(), Answer::NoRecords);
    let sel = selector(&fake, None);
    configure(&sel, &["a"], NOW);

    assert_eq!(sel.lookup("git.corp.example", NOW).await, Ok(vec![ip(9)]));
    assert_eq!(fake.system_calls.load(Ordering::SeqCst), 1);
    assert!(
        sel.status().fallback_warning.is_none(),
        "NXDOMAIN is not a failure"
    );
}

#[tokio::test]
async fn every_resolver_failing_falls_back_to_the_system_with_a_warning() {
    let fake = fake(&[("a", Err("timeout")), ("b", Err("refused"))]);
    let sel = selector(&fake, None);
    configure(&sel, &["a", "b"], NOW);

    assert_eq!(sel.lookup("api.example.com", NOW).await, Ok(vec![ip(9)]));
    let status = sel.status();
    assert!(status.active.is_none());
    assert!(status.fallback_warning.is_some());
    assert!(sel.take_retest_wanted());
    assert!(!sel.take_retest_wanted(), "taking clears it");

    // A later lookup whose resolvers all fail at lookup time warns too.
    let fake = fake_with_failing_lookups();
    let sel = selector(&fake, None);
    configure(&sel, &["a"], NOW);
    sel.lookup("api.example.com", NOW).await.unwrap();
    assert!(sel.status().fallback_warning.is_some());
}

fn fake_with_failing_lookups() -> Arc<Fake> {
    let fake = fake(&[("a", Ok(5))]);
    fake.answers
        .lock()
        .unwrap()
        .insert("a".into(), Answer::Fail);
    fake
}

#[tokio::test]
async fn no_usable_resolver_configured_warns_and_uses_the_system() {
    let fake = fake(&[]);
    let sel = selector(&fake, None);
    let refused = vec![Refused {
        name: "Home".to_string(),
        protocol: DnsProtocol::Plain,
        reason: "plain DNS is refused".to_string(),
    }];
    assert!(!sel.configure(DnsMode::Custom, Vec::new(), refused, "x".into(), NOW));
    assert_eq!(sel.lookup("api.example.com", NOW).await, Ok(vec![ip(9)]));
    let status = sel.status();
    assert!(status.fallback_warning.is_some());
    assert_eq!(
        status.candidates[0].error.as_deref(),
        Some("plain DNS is refused")
    );
    assert_eq!(fake.probe_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn system_mode_never_measures() {
    let fake = fake(&[("a", Ok(5))]);
    let sel = selector(&fake, None);
    assert!(!sel.configure(DnsMode::System, Vec::new(), Vec::new(), "s".into(), NOW));
    assert_eq!(sel.lookup("api.example.com", NOW).await, Ok(vec![ip(9)]));
    assert!(!sel.begin_retest());
    let status = sel.status();
    assert_eq!(status.dns_mode, DnsMode::System);
    assert!(status.fallback_warning.is_none());
    assert_eq!(fake.probe_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_fresh_cached_pick_is_reused_and_expires_after_a_day() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dns-pick.json");
    let fake = fake(&[("a", Ok(30)), ("b", Ok(10))]);
    let first = selector(&fake, Some(path.clone()));
    configure(&first, &["a", "b"], NOW);
    first.ensure_measured(NOW).await;
    assert!(path.is_file());

    // Same candidates, an hour later: the cache answers, nothing is probed.
    let fresh = fake_counting();
    let second = selector(&fresh, Some(path.clone()));
    assert!(!configure(&second, &["a", "b"], NOW + 3600));
    second.ensure_measured(NOW + 3600).await;
    assert_eq!(fresh.probe_calls.load(Ordering::SeqCst), 0);
    assert_eq!(second.status().active.map(|a| a.id), Some("b".to_string()));

    // A day later the cache is stale.
    let stale = selector(&fresh, Some(path.clone()));
    assert!(configure(
        &stale,
        &["a", "b"],
        NOW + PICK_TTL.as_secs() as i64
    ));

    // Other candidates do not reuse it either.
    let other = selector(&fresh, Some(path));
    assert!(configure(&other, &["a", "c"], NOW + 60));
}

fn fake_counting() -> Arc<Fake> {
    fake(&[("a", Ok(1)), ("b", Ok(1))])
}

#[tokio::test]
async fn reconfiguring_with_the_same_candidates_keeps_the_ranking() {
    let fake = fake(&[("a", Ok(3))]);
    let sel = selector(&fake, None);
    configure(&sel, &["a"], NOW);
    sel.ensure_measured(NOW).await;
    assert!(!configure(&sel, &["a"], NOW + 5));
    assert_eq!(sel.status().candidates.len(), 1);
    assert!(
        configure(&sel, &["a", "b"], NOW + 5),
        "new candidates measure again"
    );
    assert!(sel.status().candidates.is_empty());
}

#[test]
fn automatic_retests_are_debounced() {
    let fake = fake(&[("a", Ok(3))]);
    let sel = selector(&fake, None);
    configure(&sel, &["a"], NOW);
    let t0 = Instant::now();
    assert!(sel.should_auto_retest(t0));
    assert!(!sel.should_auto_retest(t0 + Duration::from_secs(5)));
    assert!(sel.should_auto_retest(t0 + RETEST_DEBOUNCE));
}

#[tokio::test]
async fn retest_measures_even_when_fresh() {
    let fake = fake(&[("a", Ok(3))]);
    let sel = selector(&fake, None);
    configure(&sel, &["a"], NOW);
    sel.ensure_measured(NOW).await;
    assert!(sel.begin_retest());
    assert!(sel.status().measuring);
    sel.retest(NOW + 1).await;
    assert_eq!(fake.probe_calls.load(Ordering::SeqCst), 2);
    assert!(!sel.status().measuring);
    assert_eq!(sel.status().measured_at, Some(NOW + 1));
}

// ---- intercepted plain DNS ----

fn plain(provider: &str) -> Candidate {
    Candidate {
        id: format!("{provider}/plain"),
        protocol: DnsProtocol::Plain,
        host: "192.0.2.1".to_string(),
        port: 53,
        path: String::new(),
        ..candidate(provider)
    }
}

fn doh(provider: &str) -> Candidate {
    Candidate {
        id: format!("{provider}/doh"),
        ..candidate(provider)
    }
}

/// `providers` each with a DoH candidate and a plain one; probe latencies and
/// identities as given: `(provider, plain_ms, doh_ms, identity)`.
fn plain_setup(rows: &[(&str, u64, u64, Identity)]) -> (Arc<Fake>, Selector<Arc<Fake>>) {
    let mut fake = Fake::default();
    let mut candidates = Vec::new();
    for (provider, plain_ms, doh_ms, identity) in rows {
        let (plain, doh) = (plain(provider), doh(provider));
        fake.probes
            .insert(plain.id.clone(), Ok(Duration::from_millis(*plain_ms)));
        fake.probes
            .insert(doh.id.clone(), Ok(Duration::from_millis(*doh_ms)));
        fake.identities.insert(plain.id.clone(), identity.clone());
        candidates.push(doh);
        candidates.push(plain);
    }
    let fake = Arc::new(fake);
    let sel = selector(&fake, None);
    let fp = crate::dns::candidates::fingerprint(&candidates, pled_harness_types::IpFamily::Auto);
    sel.configure(DnsMode::Auto, candidates, Vec::new(), fp, NOW);
    (fake, sel)
}

fn text(value: &str) -> Identity {
    Identity::Text(value.to_string())
}

fn status_of(sel: &Selector<Arc<Fake>>, id: &str) -> pled_harness_types::DnsCandidateStatus {
    sel.status()
        .candidates
        .into_iter()
        .find(|c| c.id == id)
        .unwrap_or_else(|| panic!("no candidate {id}"))
}

#[tokio::test]
async fn one_identity_for_different_providers_marks_plain_intercepted_and_never_picks_it() {
    let (_fake, sel) = plain_setup(&[
        ("cloudflare", 1, 144, text("dnsmasq-2.90")),
        ("google", 1, 200, text("dnsmasq-2.90")),
        ("quad9", 1, 311, text("DNSMASQ-2.90")),
    ]);
    sel.ensure_measured(NOW).await;

    let status = sel.status();
    // The 1 ms plain answers lose to the 144 ms DoH one: they are not Cloudflare.
    assert_eq!(
        status.active.map(|a| a.id),
        Some("cloudflare/doh".to_string())
    );
    for provider in ["cloudflare", "google", "quad9"] {
        let c = status_of(&sel, &format!("{provider}/plain"));
        let reason = c.intercepted.unwrap_or_default();
        assert!(reason.contains("same server identity"), "{reason}");
        assert!(c.error.is_none(), "intercepted is not a failure");
        assert_eq!(c.latency_ms, Some(1));
    }
    assert!(status.fallback_warning.is_none());
    // Intercepted entries rank after every trusted answer.
    let order: Vec<&str> = status.candidates.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(
        &order[3..],
        ["cloudflare/plain", "google/plain", "quad9/plain"]
    );
}

#[tokio::test]
async fn distinct_identities_in_the_documented_format_keep_the_plain_candidates() {
    // Equal timings alone must not condemn resolvers that prove who they are.
    let (_fake, sel) = plain_setup(&[
        ("cloudflare", 1, 144, text("fra12")),
        ("quad9", 1, 311, text("res722.fra")),
    ]);
    sel.ensure_measured(NOW).await;

    assert!(status_of(&sel, "cloudflare/plain").intercepted.is_none());
    assert!(status_of(&sel, "quad9/plain").intercepted.is_none());
    let active = sel.status().active.map(|a| a.id);
    assert!(matches!(
        active.as_deref(),
        Some("cloudflare/plain" | "quad9/plain")
    ));
}

#[tokio::test]
async fn an_identity_contradicting_the_provider_is_intercepted_with_the_rest() {
    let (_fake, sel) = plain_setup(&[
        ("cloudflare", 3, 144, text("openwrt-router")),
        ("google", 9, 200, Identity::Unsupported),
        ("quad9", 4, 311, text("res722.fra")),
    ]);
    sel.ensure_measured(NOW).await;

    let reason = status_of(&sel, "cloudflare/plain")
        .intercepted
        .unwrap_or_default();
    assert!(reason.contains("not a cloudflare server"), "{reason}");
    // Interception proven: Google (cannot prove itself) is not trusted either.
    assert!(status_of(&sel, "google/plain").intercepted.is_some());
    // Quad9 proved itself with a documented identity and stays.
    assert!(status_of(&sel, "quad9/plain").intercepted.is_none());
}

#[tokio::test]
async fn unsupported_probe_falls_back_to_the_timing_signal() {
    // Plain answers in lockstep (1 ms) while encrypted endpoints differ widely.
    let rows = [
        ("cloudflare", 1, 144, Identity::Unsupported),
        ("google", 1, 200, Identity::NoAnswer),
        ("quad9", 1, 311, Identity::Unsupported),
    ];
    let (_fake, sel) = plain_setup(&rows);
    sel.ensure_measured(NOW).await;
    let reason = status_of(&sel, "google/plain")
        .intercepted
        .unwrap_or_default();
    assert!(reason.contains("looks intercepted"), "{reason}");
    assert_eq!(
        sel.status().active.map(|a| a.id),
        Some("cloudflare/doh".to_string())
    );

    // Plain answers that differ like real resolvers do are kept.
    let (_fake, sel) = plain_setup(&[
        ("cloudflare", 4, 144, Identity::Unsupported),
        ("google", 22, 200, Identity::Unsupported),
        ("quad9", 41, 311, Identity::Unsupported),
    ]);
    sel.ensure_measured(NOW).await;
    assert!(status_of(&sel, "google/plain").intercepted.is_none());
    assert_eq!(
        sel.status().active.map(|a| a.id),
        Some("cloudflare/plain".to_string())
    );

    // Lockstep plain answers next to encrypted ones that are alike too: no signal.
    let (_fake, sel) = plain_setup(&[
        ("cloudflare", 1, 12, Identity::Unsupported),
        ("google", 1, 14, Identity::Unsupported),
    ]);
    sel.ensure_measured(NOW).await;
    assert!(status_of(&sel, "google/plain").intercepted.is_none());
}

#[tokio::test]
async fn every_trusted_resolver_failing_leaves_intercepted_plain_unused_with_a_warning() {
    let (fake, sel) = plain_setup(&[
        ("cloudflare", 1, 144, text("dnsmasq")),
        ("google", 1, 200, text("dnsmasq")),
    ]);
    // Both DoH endpoints die at lookup time.
    for id in ["cloudflare/doh", "google/doh"] {
        fake.answers.lock().unwrap().insert(id.into(), Answer::Fail);
    }
    assert_eq!(sel.lookup("api.example.com", NOW).await, Ok(vec![ip(9)]));
    assert!(
        !fake
            .lookups
            .lock()
            .unwrap()
            .iter()
            .any(|id| id.ends_with("/plain"))
    );
    let status = sel.status();
    assert!(status.active.is_none());
    let warning = status.fallback_warning.unwrap_or_default();
    assert!(warning.contains("intercepted"), "{warning}");
}

#[tokio::test]
async fn custom_plain_resolvers_are_never_judged_by_identity() {
    let mut fake = Fake::default();
    let mut custom = plain("custom:Home");
    custom.id = "custom:Home/plain".to_string();
    fake.probes
        .insert(custom.id.clone(), Ok(Duration::from_millis(1)));
    fake.identities
        .insert(custom.id.clone(), text("dnsmasq-2.90"));
    let fake = Arc::new(fake);
    let sel = selector(&fake, None);
    let candidates = vec![custom];
    let fp = crate::dns::candidates::fingerprint(&candidates, pled_harness_types::IpFamily::Auto);
    sel.configure(DnsMode::Custom, candidates, Vec::new(), fp, NOW);
    sel.ensure_measured(NOW).await;
    assert_eq!(
        sel.status().active.map(|a| a.id),
        Some("custom:Home/plain".to_string())
    );
}
