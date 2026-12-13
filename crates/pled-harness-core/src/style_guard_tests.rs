use pled_harness_rules::{Finding, Severity};
use pled_harness_types::SessionId;

use super::*;

fn finding(rule: &str, max: u32) -> Finding {
    Finding {
        rule: rule.to_string(),
        severity: Severity::Warn,
        line: 1,
        snippet: "x".to_string(),
        message: format!("message of {rule}"),
        max_per_turn: max,
    }
}

#[test]
fn limiter_resets_only_when_the_turn_marker_changes() {
    let mut guard = SessionGuard::default();
    assert_eq!(
        guard
            .limiter_for("main", 1)
            .admit(vec![finding("a", 1)])
            .len(),
        1
    );
    // same turn: budget spent
    assert!(
        guard
            .limiter_for("main", 1)
            .admit(vec![finding("a", 1)])
            .is_empty()
    );
    // another agent has its own budget
    assert_eq!(
        guard
            .limiter_for("sub", 1)
            .admit(vec![finding("a", 1)])
            .len(),
        1
    );
    // new user message: fresh budget
    assert_eq!(
        guard
            .limiter_for("main", 2)
            .admit(vec![finding("a", 1)])
            .len(),
        1
    );
}

#[test]
fn agent_table_is_capped() {
    let mut guard = SessionGuard::default();
    for i in 0..(MAX_AGENTS_PER_SESSION + 5) {
        guard.limiter_for(&format!("agent-{i}"), 1);
        assert!(guard.agents.len() <= MAX_AGENTS_PER_SESSION);
    }
}

#[test]
fn interleaved_agents_keep_their_own_retries() {
    let mut guard = SessionGuard::default();
    // 64 agents, two rounds each: every agent spends its two stream retries.
    for _round in 0..2 {
        for i in 0..64 {
            guard
                .limiter_for(&format!("agent-{i}"), 1)
                .admit_stream(vec![finding("a", 9)]);
        }
    }
    for i in 0..64 {
        assert_eq!(
            guard.limiter_for(&format!("agent-{i}"), 1).retries(),
            2,
            "agent-{i} lost its retry budget"
        );
    }
}

#[test]
fn eviction_drops_only_the_least_recent_agent() {
    let mut guard = SessionGuard::default();
    guard
        .limiter_for("hot", 1)
        .admit_stream(vec![finding("a", 9)]);
    for i in 0..(MAX_AGENTS_PER_SESSION * 2) {
        guard.limiter_for(&format!("agent-{i}"), 1);
        // "hot" keeps being used, so it stays the most recent agent.
        guard.limiter_for("hot", 1);
        assert!(guard.agents.len() <= MAX_AGENTS_PER_SESSION);
    }
    assert!(guard.agents.contains_key("hot"));
    assert_eq!(guard.limiter_for("hot", 1).retries(), 1);
    // The newest cold agents are still tracked; the oldest were evicted one by one.
    let newest = format!("agent-{}", MAX_AGENTS_PER_SESSION * 2 - 1);
    assert!(guard.agents.contains_key(&newest));
    assert!(!guard.agents.contains_key("agent-0"));
}

#[test]
fn pins_one_line_per_rule_and_caps_the_list() {
    let mut guard = SessionGuard::default();
    guard.pin(&[finding("a", 3), finding("a", 3), finding("b", 3)]);
    assert_eq!(guard.pinned.len(), 2);
    assert!(guard.pinned[0].starts_with("[style-guard] a:"));
    guard.pin(&[finding("a", 3)]);
    assert_eq!(guard.pinned.len(), 2);

    for i in 0..(MAX_PINNED + 10) {
        guard.pin(&[finding(&format!("rule-{i}"), 3)]);
    }
    assert_eq!(guard.pinned.len(), MAX_PINNED);
    assert!(
        guard
            .pinned
            .last()
            .is_some_and(|l| l.contains(&format!("rule-{}", MAX_PINNED + 9)))
    );
    assert!(
        !guard
            .pinned
            .iter()
            .any(|l| l.starts_with("[style-guard] a:"))
    );
}

/// The registry is process-wide: tests that fill it (LRU eviction) must not run
/// concurrently with tests that count references held by it.
static REGISTRY_TESTS: Mutex<()> = Mutex::new(());

/// One test on purpose: the registry is process-wide, so the LRU eviction part must
/// not run concurrently with the pinned-reminder part.
#[test]
fn registry_pins_forgets_and_evicts_lru() {
    let _serial = REGISTRY_TESTS.lock().unwrap_or_else(|p| p.into_inner());
    let id = SessionId::new("pled-style-guard-test-pinned");
    let key = id.to_string();
    with_session(&key, |g| g.pin(&[finding("keep-me", 3)]));
    let pinned = pinned_reminders(&id);
    assert_eq!(pinned.len(), 1);
    assert!(pinned[0].contains("keep-me"));
    forget_session(&id);
    assert!(pinned_reminders(&id).is_empty());

    let ids: Vec<String> = (0..MAX_SESSIONS + 3)
        .map(|i| format!("lru-test-{i}"))
        .collect();
    for id in &ids {
        with_session(id, |g| g.pin(&[finding("r", 1)]));
    }
    let len = REGISTRY
        .get()
        .map(|r| r.lock().unwrap_or_else(|p| p.into_inner()).sessions.len())
        .unwrap_or(0);
    assert!(len <= MAX_SESSIONS, "registry grew to {len}");
    for id in &ids {
        forget_session(&SessionId::new(id.clone()));
    }
}

fn rules_fingerprint() -> Fingerprint {
    LoadOptions {
        builtin: false,
        disable: Vec::new(),
        project_dir: None,
        global_dir: None,
    }
    .fingerprint()
}

#[test]
fn ruleset_is_trusted_for_the_ttl_then_rechecked() {
    let mut guard = SessionGuard::default();
    let t0 = Instant::now();
    assert!(guard.fresh_ruleset(t0).is_none(), "nothing cached yet");
    guard.ruleset = Some((rules_fingerprint(), Arc::new(RuleSet::default())));
    assert!(guard.fresh_ruleset(t0).is_none(), "never checked");
    guard.ruleset_checked = Some(t0);
    // 100 lookups inside the TTL never ask for a fingerprint.
    for i in 0..100u64 {
        let now = t0 + Duration::from_millis(i * 10);
        assert!(guard.fresh_ruleset(now).is_some());
    }
    // Past the TTL the caller must fingerprint again (picks up edited rule files).
    assert!(guard.fresh_ruleset(t0 + RULESET_TTL).is_none());
}

fn project_rules_options(dir: &std::path::Path) -> LoadOptions {
    LoadOptions {
        builtin: true,
        disable: Vec::new(),
        project_dir: Some(dir.join(".pled").join("rules")),
        global_dir: None,
    }
}

/// N sessions of one project share ONE compiled set (the built-in layer is parsed
/// once per process too), and closing them releases every reference.
#[test]
fn sessions_of_a_project_share_one_rule_set_and_release_it_on_close() {
    let _serial = REGISTRY_TESTS.lock().unwrap_or_else(|p| p.into_inner());
    let dir = tempfile::tempdir().expect("tempdir");
    let rules = dir.path().join(".pled").join("rules");
    std::fs::create_dir_all(&rules).expect("mkdir");
    std::fs::write(
        rules.join("mine.md"),
        "---\nname: my-rule\nlanguages: [rs]\nmatch: 'foo'\n---\nno foo\n",
    )
    .expect("write");
    let opts = project_rules_options(dir.path());
    let fp = opts.fingerprint();

    const N: usize = 40;
    let ids: Vec<String> = (0..N).map(|i| format!("share-test-{i}")).collect();
    let mut cache = ruleset_cache::SetCache::default();
    let mut loads = 0;
    let sets: Vec<Arc<RuleSet>> = ids
        .iter()
        .map(|_| {
            cache.get_or_load(&fp, || {
                loads += 1;
                Arc::new(RuleSet::load(&opts).set)
            })
        })
        .collect();
    assert_eq!(loads, 1, "{N} sessions compiled the project's rules once");
    assert!(sets.iter().all(|s| Arc::ptr_eq(s, &sets[0])));
    assert_eq!(Arc::strong_count(&sets[0]), N, "cache holds only a Weak");
    assert_eq!(cache.len(), 1);
    // The built-in layer is shared across *different* sets too: no per-set compile.
    let other = RuleSet::load(&LoadOptions {
        disable: vec!["my-rule".to_string()],
        ..opts.clone()
    })
    .set;
    let builtin = |s: &RuleSet| s.get("rust-no-unwrap-expect").map(|r| r.pattern.clone());
    if let (Some(a), Some(b)) = (builtin(&sets[0]), builtin(&other)) {
        assert!(a.same_program(&b));
    }

    // Through the registry: each session holds one reference; forgetting releases it.
    let weak = Arc::downgrade(&sets[0]);
    for id in &ids {
        let set = sets[0].clone();
        with_session(id, |g| g.ruleset = Some((fp.clone(), set)));
    }
    assert_eq!(Arc::strong_count(&sets[0]), 2 * N);
    drop(sets);
    assert_eq!(weak.strong_count(), N, "only the sessions hold it");
    for id in &ids {
        forget_session(&SessionId::new(id.clone()));
    }
    assert_eq!(
        weak.strong_count(),
        0,
        "closing every session freed the set"
    );
    assert!(weak.upgrade().is_none());
    // A dead entry is pruned and reloaded, not resurrected.
    let again = cache.get_or_load(&fp, || {
        loads += 1;
        Arc::new(RuleSet::load(&opts).set)
    });
    assert_eq!(loads, 2);
    assert_eq!(cache.len(), 1);
    drop(again);
}

#[test]
fn the_set_cache_is_capped_and_keyed_by_fingerprint() {
    let mut cache = ruleset_cache::SetCache::default();
    let mut held = Vec::new();
    for i in 0..(MAX_CACHED_SETS + 5) {
        let fp = LoadOptions {
            builtin: false,
            disable: vec![format!("rule-{i}")],
            project_dir: None,
            global_dir: None,
        }
        .fingerprint();
        held.push(cache.get_or_load(&fp, || Arc::new(RuleSet::default())));
        assert!(cache.len() <= MAX_CACHED_SETS);
    }
    // The same fingerprint hands out the same Arc.
    let fp = LoadOptions {
        builtin: false,
        disable: vec![format!("rule-{}", MAX_CACHED_SETS + 4)],
        project_dir: None,
        global_dir: None,
    }
    .fingerprint();
    let again = cache.get_or_load(&fp, || Arc::new(RuleSet::default()));
    assert!(Arc::ptr_eq(&again, &held[MAX_CACHED_SETS + 4]));
}
