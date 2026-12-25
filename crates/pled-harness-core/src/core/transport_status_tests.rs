use super::*;

fn status(installed: bool) -> TransportStatus {
    TransportStatus {
        installed,
        version: None,
        signed_in: Some(installed),
        detail: String::new(),
        login_hint: String::new(),
    }
}

#[test]
fn empty_cache_is_stale_and_fresh_cache_is_not() {
    let now = Instant::now();
    let mut cache = TransportStatusCache::default();
    assert!(cache.is_stale(now));
    cache.store(
        BTreeMap::from([("claude-sub".to_owned(), status(true))]),
        now,
    );
    assert!(!cache.is_stale(now + Duration::from_secs(10)));
    assert!(cache.is_stale(now + TRANSPORT_STATUS_TTL));
}

#[test]
fn invalidate_keeps_last_statuses_until_the_next_probe() {
    let now = Instant::now();
    let mut cache = TransportStatusCache::default();
    cache.store(
        BTreeMap::from([("antigravity".to_owned(), status(false))]),
        now,
    );
    cache.invalidate();
    assert!(cache.is_stale(now));
    assert_eq!(cache.statuses().len(), 1);
}

fn saved(dir: &std::path::Path, sig: &str, probed_at_ms: u64) -> std::path::PathBuf {
    let path = dir.join("transport-status.json");
    let mut cache = TransportStatusCache::default();
    cache.set_config_sig(sig.to_owned());
    cache.store(
        BTreeMap::from([("claude-sub".to_owned(), status(true))]),
        Instant::now(),
    );
    write_record(&path, &cache.record(probed_at_ms));
    path
}

#[test]
fn saved_probe_roundtrips_and_a_young_one_is_fresh() {
    let dir = tempfile::tempdir().unwrap();
    let now_ms = 10_000_000;
    let path = saved(dir.path(), "sig", now_ms - 60_000);
    let now = Instant::now();
    let cache = TransportStatusCache::load(&path, "sig", now, now_ms);
    assert_eq!(cache.statuses().get("claude-sub"), Some(&status(true)));
    assert!(!cache.is_stale(now), "a one-minute-old probe is trusted");
    assert!(cache.is_stale(now + TRANSPORT_STATUS_TTL));
    assert_eq!(cache.config_sig(), "sig");
}

#[test]
fn an_old_saved_probe_is_served_but_stale() {
    let dir = tempfile::tempdir().unwrap();
    let now_ms = 100_000_000;
    let path = saved(dir.path(), "sig", now_ms - 3_600_000);
    let now = Instant::now();
    let cache = TransportStatusCache::load(&path, "sig", now, now_ms);
    assert_eq!(cache.statuses().len(), 1, "shown at once");
    assert!(cache.is_stale(now), "and re-probed by the first ListAuth");
}

#[test]
fn another_transports_config_discards_the_saved_probe() {
    let dir = tempfile::tempdir().unwrap();
    let path = saved(dir.path(), "claude=/old/claude", 5_000);
    let cache = TransportStatusCache::load(&path, "claude=/new/claude", Instant::now(), 6_000);
    assert!(cache.statuses().is_empty());
    assert!(cache.is_stale(Instant::now()));
    assert_eq!(cache.config_sig(), "claude=/new/claude");
}

#[test]
fn missing_corrupt_or_foreign_version_files_load_empty() {
    let dir = tempfile::tempdir().unwrap();
    let now = Instant::now();
    let missing = dir.path().join("nope.json");
    assert!(
        TransportStatusCache::load(&missing, "s", now, 1)
            .statuses()
            .is_empty()
    );

    let corrupt = dir.path().join("corrupt.json");
    std::fs::write(&corrupt, b"{ not json").unwrap();
    assert!(
        TransportStatusCache::load(&corrupt, "s", now, 1)
            .statuses()
            .is_empty()
    );

    let future = dir.path().join("future.json");
    std::fs::write(
        &future,
        br#"{"version":99,"config_sig":"s","probed_at_ms":1,"statuses":{}}"#,
    )
    .unwrap();
    let loaded = TransportStatusCache::load(&future, "s", now, 1);
    assert!(loaded.statuses().is_empty());
    assert!(loaded.is_stale(now));
}

#[test]
fn writing_leaves_no_temp_file_behind() {
    let dir = tempfile::tempdir().unwrap();
    saved(dir.path(), "sig", 1);
    let names: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["transport-status.json".to_owned()]);
}

#[test]
fn config_sig_follows_the_transports_section_only() {
    let mut config = Config::default();
    let base = config_sig(&config);
    config.ui.beginner_mode = !config.ui.beginner_mode;
    assert_eq!(config_sig(&config), base);
    config.transports.claude.command = "/opt/bin/claude".to_owned();
    assert_ne!(config_sig(&config), base);
}
