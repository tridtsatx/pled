use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use pled_harness_types::SessionId;

use super::disk::{MAX_FILE_BYTES, MAX_TOTAL_BYTES};
use super::*;

fn tmp_cache() -> (tempfile::TempDir, DiskCache) {
    let dir = tempfile::tempdir().unwrap();
    let cache = DiskCache::new(dir.path().join("cache"));
    (dir, cache)
}

fn session(id: u64) -> SessionMeta {
    SessionMeta {
        updated_at_ms: id,
        effort: pled_harness_types::Effort::Medium,
        mode: pled_harness_types::Mode::Build,
        ..SessionMeta::new(
            SessionId::new(format!("pled-test-{id:04x}")),
            PathBuf::from("/tmp"),
            pled_harness_types::ModelRoute::new("p", "m"),
        )
    }
}

fn model(name: &str) -> ModelInfo {
    ModelInfo {
        route: pled_harness_types::ModelRoute::new("p", name),
        display_name: name.to_string(),
        context_window: None,
        supports_reasoning: false,
        supports_vision: false,
        supported_efforts: None,
        pricing: None,
        ..Default::default()
    }
}

#[test]
fn missing_file_reads_as_none() {
    let (_tmp, cache) = tmp_cache();
    assert!(cache.read::<Vec<String>>("models", 1).is_none());
    // A missing directory is a miss too.
    let (_tmp, cache) = tmp_cache();
    let gone = DiskCache::new(cache.dir().join("nope"));
    assert!(gone.read::<Vec<String>>("models", 1).is_none());
}

#[test]
fn default_disabled_cache_never_reads_or_writes_cwd() {
    let cache = DiskCache::default();
    assert!(cache.is_disabled());
    assert!(
        cache
            .try_write("auth_disabled_probe", 1, &vec!["x"])
            .is_err()
    );
    cache.write("auth_disabled_probe", 1, &vec!["x"]);
    assert!(
        cache
            .read::<Vec<String>>("auth_disabled_probe", 1)
            .is_none()
    );
    cache.invalidate("auth_disabled_probe", 1);
    assert!(!std::path::Path::new("auth_disabled_probe.v1.json").exists());
}

#[test]
fn corrupt_file_reads_as_none_and_never_panics() {
    let (_tmp, cache) = tmp_cache();
    std::fs::create_dir_all(cache.dir()).unwrap();
    std::fs::write(cache.dir().join("models.v1.json"), b"not json {{{").unwrap();
    std::fs::write(
        cache.dir().join("sessions.v1.json"),
        b"{\"written_at_ms\":1,\"data\":\"wrong shape\"}",
    )
    .unwrap();
    assert!(cache.read::<Vec<ModelInfo>>("models", 1).is_none());
    assert!(cache.read::<Vec<SessionMeta>>("sessions", 1).is_none());
}

#[test]
fn roundtrip_write_read() {
    let (_tmp, cache) = tmp_cache();
    let sessions = vec![session(1), session(2)];
    cache.write("sessions", 1, &sessions);
    let e = cache.read::<Vec<SessionMeta>>("sessions", 1).unwrap();
    assert_eq!(e.data.len(), 2);
    assert!(e.written_at_ms > 0);
    // A different schema version is a different file — a miss.
    assert!(cache.read::<Vec<SessionMeta>>("sessions", 2).is_none());
}

#[test]
fn oversized_payload_is_refused() {
    let (_tmp, cache) = tmp_cache();
    // ~2 MiB of JSON — over the 1 MiB file cap.
    let big: Vec<String> = vec!["x".repeat(64); 40_000];
    cache.write("models", 1, &big);
    assert!(cache.read::<Vec<String>>("models", 1).is_none());
    assert!(!cache.dir().join("models.v1.json").exists());
}

#[test]
fn oversized_existing_file_is_removed_on_read() {
    let (_tmp, cache) = tmp_cache();
    std::fs::create_dir_all(cache.dir()).unwrap();
    let path = cache.dir().join("models.v1.json");
    std::fs::write(&path, vec![b'x'; (MAX_FILE_BYTES + 1) as usize]).unwrap();
    assert!(cache.read::<Vec<String>>("models", 1).is_none());
    assert!(!path.exists(), "oversized file should be removed");
}

#[test]
fn caps_evict_oldest_by_mtime() {
    let (_tmp, cache) = tmp_cache();
    std::fs::create_dir_all(cache.dir()).unwrap();
    // Nine ~1 MiB files ≈ 8.9 MiB — over the 8 MiB cap; evicting the oldest
    // brings the total back under it.
    let body = vec![b'x'; (MAX_FILE_BYTES - 64 * 1024) as usize];
    assert!(
        body.len() as u64 * 9 > MAX_TOTAL_BYTES,
        "test needs >8MiB of cache files"
    );
    for (name, secs_ago) in [
        ("a.v1.json", 900u64),
        ("b.v1.json", 800),
        ("c.v1.json", 700),
        ("d.v1.json", 600),
        ("e.v1.json", 500),
        ("f.v1.json", 400),
        ("g.v1.json", 300),
        ("h.v1.json", 200),
        ("i.v1.json", 100),
    ] {
        let p = cache.dir().join(name);
        std::fs::write(&p, &body).unwrap();
        let t = SystemTime::now() - Duration::from_secs(secs_ago);
        std::fs::File::options()
            .write(true)
            .open(&p)
            .unwrap()
            .set_modified(t)
            .unwrap();
    }
    let report = cache.enforce_caps();
    assert_eq!(report.evicted, 1);
    assert!(!cache.dir().join("a.v1.json").exists());
    assert!(cache.dir().join("i.v1.json").exists());
    assert!(report.total_bytes <= MAX_TOTAL_BYTES);
}

#[test]
fn caps_ignore_foreign_files() {
    let (_tmp, cache) = tmp_cache();
    std::fs::create_dir_all(cache.dir()).unwrap();
    std::fs::write(cache.dir().join("catalog.json"), vec![b'x'; 1024]).unwrap();
    std::fs::write(cache.dir().join("notes.txt"), b"hi").unwrap();
    let report = cache.enforce_caps();
    assert_eq!(report.evicted, 0);
    assert!(cache.dir().join("catalog.json").exists());
    assert!(cache.dir().join("notes.txt").exists());
}

#[test]
fn stale_rules_per_kind() {
    let now = 1_000_000_000u64;
    let session_start = now - 60_000;
    let ttl = 86_400u64; // 24 h
    // Models: stale only past the catalog TTL.
    assert!(!is_stale(
        ListKind::Models,
        now - 3_600_000,
        now,
        session_start,
        ttl
    ));
    assert!(is_stale(
        ListKind::Models,
        now - 90_000_000,
        now,
        session_start,
        ttl
    ));
    // Marketplace: stale past 1 h.
    assert!(!is_stale(
        ListKind::Marketplace,
        now - 1_800_000,
        now,
        session_start,
        ttl
    ));
    assert!(is_stale(
        ListKind::Marketplace,
        now - 7_200_000,
        now,
        session_start,
        ttl
    ));
    // Session-scoped kinds: anything written before this run is stale.
    for kind in [
        ListKind::Plugins,
        ListKind::McpServers,
        ListKind::Sessions,
        ListKind::Commands,
    ] {
        assert!(
            !is_stale(kind, session_start + 1, now, session_start, ttl),
            "{kind:?} written this session must be fresh"
        );
        assert!(
            is_stale(kind, session_start - 1, now, session_start, ttl),
            "{kind:?} written before this session must be stale"
        );
    }
}

#[test]
fn badge_rules() {
    let mut lists = Lists::default();
    assert_eq!(lists.badge(ListKind::Models), None);
    lists.mark_sent(ListKind::Models);
    assert_eq!(lists.badge(ListKind::Models), Some(Badge::Loading));
    lists.apply_cached(ListKind::Models, true);
    assert_eq!(lists.badge(ListKind::Models), Some(Badge::OfflineCopy));
    lists.on_reply(ListKind::Models, true);
    assert_eq!(lists.badge(ListKind::Models), None);
    // A failed refresh keeps the stale badge.
    lists.apply_cached(ListKind::Sessions, true);
    lists.mark_sent(ListKind::Sessions);
    assert_eq!(lists.badge(ListKind::Sessions), Some(Badge::OfflineCopy));
    lists.on_reply(ListKind::Sessions, false);
    assert_eq!(lists.badge(ListKind::Sessions), Some(Badge::OfflineCopy));
}

#[test]
fn startup_load_filters_mismatched_contexts() {
    let (_tmp, cache) = tmp_cache();
    cache.write(
        "mcp",
        1,
        &McpPayload {
            config_sig: "sig-a".to_string(),
            servers: Vec::new(),
        },
    );
    cache.write(
        "marketplace",
        1,
        &MarketplacePayload {
            source: "owner/repo".to_string(),
            plugins: Vec::new(),
        },
    );

    // Matching context → all hit.
    let ctx = LoadCtx {
        mcp_sig: "sig-a".to_string(),
        marketplace_source: "owner/repo".to_string(),
    };
    let load = startup_load(&cache, &ctx);
    assert!(load.snapshot.mcp_servers.is_some());
    assert!(load.snapshot.marketplace.is_some());

    // Re-written after the matching read consumed the files (mismatched reads
    // invalidate, so re-seed first).
    cache.write(
        "mcp",
        1,
        &McpPayload {
            config_sig: "sig-a".to_string(),
            servers: Vec::new(),
        },
    );
    cache.write(
        "marketplace",
        1,
        &MarketplacePayload {
            source: "owner/repo".to_string(),
            plugins: Vec::new(),
        },
    );

    // Different sig/source → all miss, and the mismatched files are gone.
    let ctx = LoadCtx {
        mcp_sig: "sig-b".to_string(),
        marketplace_source: "other/repo".to_string(),
    };
    let load = startup_load(&cache, &ctx);
    assert!(load.snapshot.mcp_servers.is_none());
    assert!(load.snapshot.marketplace.is_none());
    assert!(!cache.dir().join("mcp.v1.json").exists());
    assert!(!cache.dir().join("marketplace.v1.json").exists());
}

#[test]
fn apply_snapshot_fills_state_and_marks_stale() {
    let mut state: ClientState = ClientState::new(
        pled_harness_types::Config::default(),
        "0.0.0-test".to_string(),
    );
    let session_start = pled_harness_types::time::now_ms();
    let snap = CacheSnapshot {
        models: Some(Entry {
            written_at_ms: session_start - 1000, // fresh: within 24 h TTL
            data: vec![model("m")],
        }),
        sessions: Some(Entry {
            written_at_ms: session_start - 1000, // before this run → stale
            data: vec![session(7)],
        }),
        ..CacheSnapshot::default()
    };
    apply_snapshot(&mut state, snap, session_start);
    assert_eq!(state.models.len(), 1);
    assert_eq!(state.sessions.len(), 1);
    assert_eq!(
        state.lists.models.freshness,
        Freshness::Cached { stale: false }
    );
    assert_eq!(
        state.lists.sessions.freshness,
        Freshness::Cached { stale: true }
    );
    assert_eq!(
        state.lists.badge(ListKind::Sessions),
        Some(Badge::OfflineCopy)
    );
    assert_eq!(state.lists.badge(ListKind::Plugins), None);
}

#[test]
fn write_creates_the_missing_cache_directory_with_its_parents() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = DiskCache::new(tmp.path().join(".cache").join("pled"));
    assert!(!cache.dir().exists());

    cache.try_write("sessions", 1, &vec![1u32, 2]).unwrap();
    cache.try_write("commands", 1, &vec![3u32]).unwrap();

    assert!(cache.dir().join("sessions.v1.json").is_file());
    assert!(cache.dir().join("commands.v1.json").is_file());
    assert_eq!(cache.read::<Vec<u32>>("sessions", 1).unwrap().data, [1, 2]);
}

#[test]
fn write_reports_an_unusable_directory_instead_of_panicking() {
    let tmp = tempfile::tempdir().unwrap();
    let blocker = tmp.path().join("file");
    std::fs::write(&blocker, b"x").unwrap();
    let cache = DiskCache::new(blocker.join("pled"));

    assert!(cache.try_write("sessions", 1, &1u32).is_err());
    cache.write("sessions", 1, &1u32);
    assert!(cache.read::<u32>("sessions", 1).is_none());
}

/// The bridge persists one list from several blocking threads at once; each used to
/// stage through the same tmp name, so the loser's rename hit ENOENT.
#[test]
fn concurrent_writes_of_one_key_all_succeed_and_leave_no_tmp_files() {
    let (_tmp, cache) = tmp_cache();
    let threads: Vec<_> = (0..8u32)
        .map(|worker| {
            let cache = cache.clone();
            std::thread::spawn(move || {
                (0..40u32)
                    .map(|round| cache.try_write("sessions", 1, &(worker * 100 + round)))
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    for thread in threads {
        for result in thread.join().unwrap() {
            result.unwrap();
        }
    }

    assert!(cache.read::<u32>("sessions", 1).is_some());
    let leftovers: Vec<_> = std::fs::read_dir(cache.dir())
        .unwrap()
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(leftovers.is_empty(), "stray tmp files: {leftovers:?}");
}

fn auth_info(
    id: &str,
    state: pled_harness_types::AuthState,
) -> pled_harness_types::ProviderAuthInfo {
    pled_harness_types::ProviderAuthInfo {
        id: id.to_string(),
        display_name: id.to_string(),
        auth_kind: "oauth".to_string(),
        detail: String::new(),
        recommended: false,
        state,
        accounts: Vec::new(),
        active: None,
    }
}

#[test]
fn auth_is_a_cacheable_list_keyed_by_list_auth() {
    assert_eq!(
        ListKind::for_request(&pled_harness_types::Request::ListAuth),
        Some(ListKind::Auth)
    );
    assert_eq!(ListKind::Auth.stem(), "auth");
    assert_eq!(ListKind::ALL.len(), 7);
    let stems: std::collections::BTreeSet<_> = ListKind::ALL.iter().map(|k| k.stem()).collect();
    assert_eq!(stems.len(), ListKind::ALL.len(), "one file per kind");
}

#[test]
fn auth_goes_stale_with_the_catalog_ttl_not_the_session() {
    let now = 1_000_000_000u64;
    let session_start = now - 60_000;
    let ttl = 86_400u64;
    // Written before this run, still inside the TTL: usable at once.
    assert!(!is_stale(
        ListKind::Auth,
        session_start - 1,
        now,
        session_start,
        ttl
    ));
    assert!(is_stale(
        ListKind::Auth,
        now - 90_000_000,
        now,
        session_start,
        ttl
    ));
}

#[test]
fn auth_survives_startup_load_and_fills_state() {
    let (_tmp, cache) = tmp_cache();
    let providers = vec![
        auth_info("claude-sub", pled_harness_types::AuthState::Configured),
        auth_info("openai", pled_harness_types::AuthState::NotConfigured),
    ];
    cache.write("auth", ListKind::Auth.schema(), &providers);

    let ctx = LoadCtx {
        mcp_sig: String::new(),
        marketplace_source: String::new(),
    };
    let load = startup_load(&cache, &ctx);
    let entry = load
        .snapshot
        .auth_providers
        .clone()
        .expect("auth cache hit");
    assert_eq!(entry.data, providers);

    let mut state: ClientState = ClientState::new(
        pled_harness_types::Config::default(),
        "0.0.0-test".to_string(),
    );
    assert!(state.auth_providers.is_empty());
    apply_snapshot(
        &mut state,
        load.snapshot,
        pled_harness_types::time::now_ms(),
    );
    assert_eq!(state.auth_providers, providers);
    assert_eq!(
        state.lists.auth.freshness,
        Freshness::Cached { stale: false }
    );
    // The auth list has its own health: the models badge is untouched.
    assert_eq!(state.lists.models.freshness, Freshness::Empty);
}

#[test]
fn corrupt_auth_file_is_a_miss() {
    let (_tmp, cache) = tmp_cache();
    std::fs::create_dir_all(cache.dir()).unwrap();
    std::fs::write(cache.dir().join("auth.v1.json"), b"[[[").unwrap();
    let ctx = LoadCtx {
        mcp_sig: String::new(),
        marketplace_source: String::new(),
    };
    assert!(startup_load(&cache, &ctx).snapshot.auth_providers.is_none());
}
