use std::fs;
use std::path::Path;

use pled_harness_config::Paths;
use pled_harness_config::logging::rotated_path;

use super::{DiskError, clear_cache, delete_old_logs};

fn put(path: &Path, bytes: usize) {
    fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    fs::write(path, vec![1u8; bytes]).expect("write");
}

#[test]
fn clearing_the_cache_empties_it_and_nothing_else() {
    let root = tempfile::tempdir().expect("tempdir");
    let paths = Paths::under(root.path());
    put(&paths.cache_dir.join("catalog.json"), 4_000);
    put(&paths.cache_dir.join("marketplace/deep/m.json"), 4_000);
    put(&paths.db_file(), 100);
    put(&paths.daemon_log(), 100);
    put(&paths.config_file, 100);

    let outcome = clear_cache(&paths).expect("clears");
    assert_eq!(outcome.removed, 2, "the file and the folder, once each");
    assert_eq!(outcome.failed, 0);
    assert!(outcome.freed_bytes >= 8_000);
    assert!(paths.cache_dir.is_dir(), "the dir itself stays");
    assert!(paths.mcp_cache_dir().is_dir(), "the mcp folder is back");
    assert!(!paths.cache_dir.join("catalog.json").exists());
    assert!(!paths.cache_dir.join("marketplace").exists());
    for kept in [
        paths.db_file(),
        paths.daemon_log(),
        paths.config_file.clone(),
    ] {
        assert!(kept.exists(), "{} survives", kept.display());
    }
    assert!(outcome.summary("Cache").contains("freed"));
}

#[test]
fn clearing_a_missing_cache_is_a_no_op() {
    let root = tempfile::tempdir().expect("tempdir");
    let outcome = clear_cache(&Paths::under(root.path())).expect("no cache is fine");
    assert_eq!(outcome.removed, 0);
    assert_eq!(outcome.summary("Cache"), "Cache: nothing to remove");
}

#[cfg(unix)]
#[test]
fn clearing_removes_a_symlink_not_what_it_points_at() {
    let root = tempfile::tempdir().expect("tempdir");
    let paths = Paths::under(root.path());
    let precious = root.path().join("precious");
    put(&precious.join("keep.txt"), 10);
    fs::create_dir_all(&paths.cache_dir).expect("mkdir");
    std::os::unix::fs::symlink(&precious, paths.cache_dir.join("link")).expect("symlink");
    clear_cache(&paths).expect("clears");
    assert!(!paths.cache_dir.join("link").exists());
    assert!(precious.join("keep.txt").exists());
}

#[test]
fn a_cache_dir_that_holds_the_store_is_refused() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut paths = Paths::under(root.path());
    paths.cache_dir = root.path().to_path_buf();
    put(&paths.db_file(), 10);
    let error = clear_cache(&paths).expect_err("refused");
    assert!(matches!(error, DiskError::CacheOverlaps(_)));
    assert!(paths.db_file().exists());
}

#[test]
fn old_logs_go_and_live_logs_stay() {
    let root = tempfile::tempdir().expect("tempdir");
    let paths = Paths::under(root.path());
    for log in [paths.daemon_log(), paths.client_log()] {
        put(&log, 100);
        put(&rotated_path(&log), 2_000);
    }
    put(&paths.acp_log(), 100);
    let outcome = delete_old_logs(&paths);
    assert_eq!(outcome.removed, 2);
    assert!(outcome.freed_bytes >= 4_000);
    for log in [paths.daemon_log(), paths.client_log(), paths.acp_log()] {
        assert!(log.exists());
        assert!(!rotated_path(&log).exists());
    }
    assert_eq!(delete_old_logs(&paths).removed, 0, "twice is harmless");
}
