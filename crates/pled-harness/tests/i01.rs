//! The Windows uninstaller's ownership rules, exercised without a real profile or registry.

use std::fs;
use std::path::Path;

#[path = "../src/win_integration/ownership.rs"]
mod ownership;
use ownership::{Profile, purge};
use pled_harness_update::ownership::Ownership;

#[test]
fn only_the_exact_registered_command_belongs_to_this_install() {
    let ours = r#""C:\Program Files\Pled\pled.exe" open-url "%1""#;
    assert_eq!(Ownership::classify(None, ours), Ownership::Missing);
    assert_eq!(
        Ownership::classify(Some(&ours.to_lowercase()), ours),
        Ownership::Ours
    );
    for foreign in [
        "",
        r#""C:\IDE\pled.exe" open-url "%1""#,
        r#""C:\Program Files\Pled\pled.exe" "%1""#,
        r#""C:\Program Files\Pled\pled.exe" open-url "%1" extra"#,
    ] {
        assert_eq!(Ownership::classify(Some(foreign), ours), Ownership::Foreign);
    }
}

fn put(root: &Path, relative: &str) {
    let file = root.join(relative);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, "original").unwrap();
}

#[test]
fn purge_is_scoped_to_roaming_config_and_local_harness_subdirectories() {
    let home = tempfile::tempdir().unwrap();
    let roaming = home.path().join("Roaming/Pled");
    let local = home.path().join("Local/Pled");
    for (root, profile, ours, theirs) in [
        (
            &roaming,
            Profile::Roaming,
            &[
                "config.toml",
                "providers.toml",
                "keybindings.toml",
                "memory.db-shm",
                "commands/one.md",
            ][..],
            &["settings.json", "themes/theme.json", "keys", "data/pled.db"][..],
        ),
        (
            &local,
            Profile::Local,
            &[
                "data/pled.db",
                "data/pled.db-wal",
                "data/images/1",
                "state/auth.json",
                "state/remote/host.key",
                "state/daemon.log.1",
                "cache/mcp/1",
                "cache/catalog.json",
                "cache/git-1234.v1.json",
                "run/daemon.pid",
            ][..],
            &[
                "config.toml",
                "extensions/a",
                "data/unknown",
                "cache/keys",
                "cache/git-1234-backup.v1.json",
                "state/client.log/unknown",
                "run/pled-stable.sock",
            ][..],
        ),
    ] {
        for name in ours.iter().chain(theirs) {
            put(root, name);
        }
        for _ in 0..2 {
            purge(root, profile).unwrap();
            for name in ours {
                assert!(!root.join(name).exists(), "{name}");
            }
            for name in theirs {
                assert_eq!(
                    fs::read_to_string(root.join(name)).unwrap(),
                    "original",
                    "{name}"
                );
            }
        }
    }
}

#[test]
fn a_harness_only_profile_is_removed_after_its_last_file() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("Local/Pled");
    put(&root, "state/auth.json");
    purge(&root, Profile::Local).unwrap();
    assert!(!root.exists());
}

#[cfg(unix)]
#[test]
fn linked_windows_profile_or_subdirectory_is_not_traversed() {
    use std::os::unix::fs::symlink;
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("Local/Pled");
    let other = home.path().join("other");
    put(&root, "run/daemon.pid");
    put(&other, "auth.json");
    put(&other, "config.toml");
    symlink(&other, root.join("state")).unwrap();
    symlink(&other, home.path().join("Roaming")).unwrap();
    purge(&root, Profile::Local).unwrap();
    purge(&home.path().join("Roaming"), Profile::Roaming).unwrap();
    assert!(other.join("auth.json").exists());
    assert!(other.join("config.toml").exists());
    assert!(!root.join("run").exists());
}
