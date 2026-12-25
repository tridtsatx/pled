use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use pled_harness_remote_client::PairingCode;
use pled_harness_types::{ModelRoute, SessionId, SessionMeta};

use super::*;
use crate::phone::{ShizukuProbe, TermuxProbe, mock::MockPhone, validate_browser_url};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let id = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "pled-android-test-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write_fake_identity(state_dir: &Path, id: &str, bytes: &[u8]) {
    let dir = host_dir(state_dir, id);
    std::fs::create_dir_all(&dir).expect("create host dir");
    std::fs::write(identity_path(&dir), bytes).expect("write identity");
}

fn session(cwd: &str, updated: u64, name: Option<&str>, branch: Option<&str>) -> SessionMeta {
    SessionMeta {
        updated_at_ms: updated,
        name: name.map(str::to_owned),
        git_branch: branch.map(str::to_owned),
        ..SessionMeta::new(
            SessionId::new(format!("ses_{updated}")),
            PathBuf::from(cwd),
            ModelRoute::new("mock", "mock-model"),
        )
    }
}

#[test]
fn legacy_identity_migrates_atomically_preserving_ciphertext() {
    let tmp = TempDir::new("migrate");
    let ciphertext = b"PLED-DEVICE\0\x01opaque-aes-gcm-ciphertext-bytes";
    std::fs::write(identity_path(tmp.path()), ciphertext).unwrap();

    assert!(migrate_legacy_identity(tmp.path()).unwrap());
    assert!(!identity_path(tmp.path()).exists());
    let migrated = std::fs::read(host_identity_path(tmp.path(), DEFAULT_NAME)).unwrap();
    assert_eq!(migrated, ciphertext);

    // Second run is a clean no-op.
    assert!(!migrate_legacy_identity(tmp.path()).unwrap());
}

#[test]
fn legacy_migration_never_overwrites_existing_default_host() {
    let tmp = TempDir::new("migrate-no-clobber");
    std::fs::write(identity_path(tmp.path()), b"legacy-bytes").unwrap();
    write_fake_identity(tmp.path(), DEFAULT_NAME, b"existing-bytes");

    assert!(!migrate_legacy_identity(tmp.path()).unwrap());
    assert_eq!(
        std::fs::read(host_identity_path(tmp.path(), DEFAULT_NAME)).unwrap(),
        b"existing-bytes"
    );
}

#[test]
fn removing_one_host_keeps_shared_keystore_key_until_zero_remain() {
    let tmp = TempDir::new("vault-guard");
    let phone = MockPhone::default();
    write_fake_identity(tmp.path(), LOCAL_TERMUX_ID, b"termux-cipher");
    write_fake_identity(tmp.path(), "workstation", b"pc-cipher");

    let remaining = remove_host_identity(tmp.path(), "workstation", &phone).unwrap();
    assert_eq!(remaining, 1);
    assert!(!host_identity_path(tmp.path(), "workstation").exists());
    assert!(host_identity_path(tmp.path(), LOCAL_TERMUX_ID).exists());
    assert!(
        phone.clear_calls.lock().unwrap().is_empty(),
        "shared Keystore key MUST NOT be cleared while another host remains"
    );

    let remaining = remove_host_identity(tmp.path(), LOCAL_TERMUX_ID, &phone).unwrap();
    assert_eq!(remaining, 0);
    assert_eq!(*phone.clear_calls.lock().unwrap(), vec![0]);
}

#[test]
fn removing_invalid_host_id_is_rejected() {
    let tmp = TempDir::new("invalid-host");
    let phone = MockPhone::default();
    assert!(remove_host_identity(tmp.path(), "../escape", &phone).is_err());
    assert!(remove_host_identity(tmp.path(), ".hidden", &phone).is_err());
}

#[test]
fn build_host_list_and_safety_badges_reflect_backends_and_uids() {
    let tmp = TempDir::new("host-list");
    write_fake_identity(tmp.path(), "desktop", b"pc");
    let probe = BackendProbe {
        termux: TermuxProbe {
            installed: true,
            version: Some("0.118.1".into()),
            play_store: false,
            run_command_granted: true,
        },
        shizuku: ShizukuProbe {
            installed: true,
            alive: true,
            permission_granted: true,
            uid: Some(2000),
        },
    };
    let hosts = build_host_list(tmp.path(), &probe);
    let ids: Vec<&str> = hosts.iter().map(|h| h.id.as_str()).collect();
    assert_eq!(ids, vec![LOCAL_TERMUX_ID, LOCAL_SHIZUKU_ID, "desktop"]);

    assert_eq!(
        safety_badge(Some(&hosts[0])),
        SafetyBadge {
            label: "Termux".into(),
            tone: BadgeTone::Local,
        }
    );
    assert_eq!(
        safety_badge(Some(&hosts[1])),
        SafetyBadge {
            label: "Shizuku · shell".into(),
            tone: BadgeTone::Warning,
        }
    );
    assert_eq!(
        safety_badge(Some(&hosts[2])),
        SafetyBadge {
            label: "desktop".into(),
            tone: BadgeTone::Remote,
        }
    );

    let root_entry = HostEntry {
        id: LOCAL_SHIZUKU_ID.into(),
        label: "Shizuku".into(),
        kind: HostKind::LocalShizuku { uid: Some(0) },
        paired: true,
        available: true,
    };
    assert_eq!(
        safety_badge(Some(&root_entry)),
        SafetyBadge {
            label: "Shizuku · root".into(),
            tone: BadgeTone::Danger,
        }
    );
}

#[test]
fn next_remote_host_id_skips_reserved_and_paired_ids() {
    let tmp = TempDir::new("next-id");
    assert_eq!(next_remote_host_id(tmp.path()), "default");
    write_fake_identity(tmp.path(), "default", b"a");
    write_fake_identity(tmp.path(), LOCAL_TERMUX_ID, b"b");
    assert_eq!(next_remote_host_id(tmp.path()), "default-2");
    write_fake_identity(tmp.path(), "default-2", b"c");
    assert_eq!(next_remote_host_id(tmp.path()), "default-3");
}

#[test]
fn default_cwd_follows_backend_rules() {
    let sessions = vec![
        session("/work/older", 10, Some("Old"), None),
        session("/work/latest", 20, Some("Latest"), None),
    ];
    assert_eq!(
        default_cwd(&HostKind::LocalShizuku { uid: Some(2000) }, &sessions),
        Some(PathBuf::from("/sdcard"))
    );
    assert_eq!(
        default_cwd(&HostKind::RemotePc, &sessions),
        Some(PathBuf::from("/work/latest"))
    );
    assert_eq!(default_cwd(&HostKind::RemotePc, &[]), None);
    assert_eq!(
        default_cwd(&HostKind::LocalTermux, &sessions),
        Some(PathBuf::from("/work/latest"))
    );
    assert!(default_cwd(&HostKind::LocalTermux, &[]).is_some());
}

#[test]
fn parse_pending_deep_link_accepts_only_valid_pled_pair_uris() {
    let valid = PairingCode {
        relay_url: "tcp://127.0.0.1:47321".into(),
        host_key: [5; 32],
        secret: [9; 32].into(),
        expires_at: 9999,
    }
    .encode();
    assert_eq!(
        parse_pending_deep_link(&valid).as_deref(),
        Some(valid.as_str())
    );
    assert_eq!(parse_pending_deep_link("https://example.com"), None);
    assert_eq!(parse_pending_deep_link("pled://other/1/abc"), None);
    assert_eq!(parse_pending_deep_link("pled://pair/1/not-valid"), None);
}

#[test]
fn backend_probe_and_launch_result_parse_key_value_payloads() {
    let probe = BackendProbe::parse_key_value(
        "termux_installed=1\ntermux_version=0.118.1\ntermux_play_store=1\n\
         termux_run_command_granted=0\nshizuku_installed=1\nshizuku_alive=1\n\
         shizuku_permission_granted=1\nshizuku_uid=2000\n",
    );
    assert!(probe.termux.installed);
    assert_eq!(probe.termux.version.as_deref(), Some("0.118.1"));
    assert!(probe.termux.play_store);
    assert!(!probe.termux.run_command_granted);
    assert!(probe.shizuku.alive);
    assert_eq!(probe.shizuku.uid, Some(2000));

    let pair_link = PairingCode {
        relay_url: "tcp://127.0.0.1:47321".into(),
        host_key: [1; 32],
        secret: [2; 32].into(),
        expires_at: 12345,
    }
    .encode();
    let payload =
        format!("ok=1\nport=47321\nexit_code=0\nstdout={{\\n\"code\":\"{pair_link}\"\\n}}\n");
    let parsed = crate::phone::DaemonLaunchResult::parse_key_value(&payload);
    assert!(parsed.ok);
    assert_eq!(parsed.port, Some(47321));
    assert_eq!(parsed.exit_code, Some(0));
    assert_eq!(parsed.pairing_code.as_deref(), Some(pair_link.as_str()));
    assert!(parsed.stdout.contains('\n'));
}

#[test]
fn validate_browser_url_allows_only_http_and_https() {
    assert!(validate_browser_url("https://auth.example.com/oauth?state=1").is_ok());
    assert!(validate_browser_url("http://127.0.0.1:1455/callback").is_ok());
    assert!(validate_browser_url("javascript:alert(1)").is_err());
    assert!(validate_browser_url("file:///etc/passwd").is_err());
    assert!(validate_browser_url("intent://scan").is_err());
    assert!(validate_browser_url("https://").is_err());
    assert!(validate_browser_url("https://example.com/\nfoo").is_err());
}

#[test]
fn next_message_id_is_unique_and_bounded() {
    let a = next_message_id();
    let b = next_message_id();
    assert_ne!(a, b);
    assert!(a.len() <= pled_harness_types::MESSAGE_ID_MAX_CHARS);
    assert!(b.len() <= pled_harness_types::MESSAGE_ID_MAX_CHARS);
}

#[test]
fn filter_sessions_matches_title_cwd_and_branch() {
    let sessions = vec![
        session("/work/alpha", 1, Some("Fix auth bug"), Some("main")),
        session(
            "/work/beta",
            2,
            Some("Refactor UI"),
            Some("feature/android"),
        ),
    ];
    assert_eq!(filter_sessions(&sessions, "").len(), 2);
    assert_eq!(filter_sessions(&sessions, "auth").len(), 1);
    assert_eq!(filter_sessions(&sessions, "beta").len(), 1);
    assert_eq!(filter_sessions(&sessions, "android").len(), 1);
    assert_eq!(filter_sessions(&sessions, "nonexistent").len(), 0);
}
