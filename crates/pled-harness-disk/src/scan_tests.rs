use std::fs;
use std::path::Path;
use std::time::Duration;

use pled_harness_config::Paths;
use pled_harness_config::logging::rotated_path;
use pled_harness_types::{DISK_CATEGORY_IDS, DiskUsage};

use super::layout::Cat;
use super::{Inputs, Limits, scan};

fn put(path: &Path, bytes: usize) {
    fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    fs::write(path, vec![1u8; bytes]).expect("write");
}

fn find<'a>(usage: &'a DiskUsage, id: &str) -> &'a pled_harness_types::DiskCategory {
    usage
        .categories
        .iter()
        .find(|c| c.id == id)
        .unwrap_or_else(|| panic!("no category {id}"))
}

fn limits() -> Limits {
    Limits {
        budget: Duration::from_secs(30),
        ..Limits::default()
    }
}

#[test]
fn the_category_order_is_the_wires() {
    let ids: Vec<&str> = Cat::ALL.iter().map(|c| c.id()).collect();
    assert_eq!(ids, DISK_CATEGORY_IDS);
}

#[test]
fn every_part_of_a_populated_home_lands_in_its_category() {
    let root = tempfile::tempdir().expect("tempdir");
    let paths = Paths::under(root.path());
    let exe = root.path().join("bin/pled");
    put(&exe, 40_000);
    put(&paths.db_file(), 30_000);
    put(&paths.data_dir.join("pled.db-wal"), 8_000);
    put(&paths.images_dir().join("ab/cd.png"), 20_000);
    put(&paths.antigravity_dir().join("workspace/x"), 7_000);
    put(&paths.data_dir.join("stray.bin"), 6_000);
    put(&paths.daemon_log(), 5_000);
    put(&rotated_path(&paths.daemon_log()), 9_000);
    put(&paths.history_file(), 3_000);
    put(&paths.spool_dir().join("t1.out"), 4_000);
    put(&paths.tool_output_dir().join("o1"), 2_000);
    put(&paths.auth_file(), 1_000);
    put(&paths.cache_dir.join("catalog.json"), 12_000);
    put(&paths.cache_dir.join("marketplace/m.json"), 3_000);
    put(&paths.config_file, 500);
    put(&paths.providers_file(), 400);
    put(&paths.memory_file().with_file_name("memory.db"), 11_000);
    put(&paths.skills_dir().join("s/SKILL.md"), 2_500);
    let plugins = root.path().join("plugins");
    put(&plugins.join("p/lib.wasm"), 13_000);

    let usage = scan(
        &Inputs {
            paths: paths.clone(),
            plugins_dir: Some(plugins),
            exe: Some(exe),
        },
        &limits(),
    );
    let at_least = |id: &str, bytes: u64| {
        let c = find(&usage, id);
        assert!(c.bytes >= bytes, "{id}: {} < {bytes}", c.bytes);
        c.clone()
    };
    assert_eq!(at_least("program", 40_000).files, 1);
    assert_eq!(at_least("sessions", 41_000).files, 3, "db, wal, history");
    assert_eq!(at_least("images", 20_000).files, 1);
    assert_eq!(at_least("providers", 7_000).files, 1);
    assert_eq!(at_least("other", 6_000).files, 1);
    assert_eq!(at_least("logs", 14_000).files, 2);
    assert_eq!(at_least("task_output", 6_000).files, 2);
    assert_eq!(at_least("state", 1_000).files, 1);
    assert_eq!(at_least("cache", 15_000).files, 2);
    assert_eq!(at_least("config", 900).files, 2);
    assert_eq!(at_least("memory", 11_000).files, 1);
    assert_eq!(at_least("skills", 2_500).files, 1);
    assert_eq!(at_least("plugins", 13_000).files, 1);
    assert!(!usage.partial);

    // The cache is reclaimable whole, the logs by their rotated file only.
    assert_eq!(
        find(&usage, "cache").reclaimable,
        find(&usage, "cache").bytes
    );
    let logs = find(&usage, "logs");
    assert!(logs.reclaimable >= 9_000 && logs.reclaimable < logs.bytes);
    assert_eq!(find(&usage, "images").reclaimable, 0);

    // Nothing counted twice: the total is what a plain walk of the files finds.
    assert_eq!(usage.total_files(), 19);
    assert_eq!(usage.disk_path, paths.data_dir.to_string_lossy());
    assert!(usage.free_bytes.is_some() && usage.disk_bytes.is_some());
    assert!(usage.scanned_at_ms > 0);
}

#[test]
fn a_config_dir_shared_with_other_files_counts_only_what_pled_names() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut paths = Paths::under(&root.path().join("home"));
    let shared = root.path().join("xdg-config");
    paths.config_file = shared.join("config.toml");
    put(&paths.config_file, 100);
    put(&shared.join("someone-elses/huge.bin"), 900_000);
    put(&shared.join("notes.txt"), 800_000);
    let usage = scan(
        &Inputs {
            paths,
            plugins_dir: None,
            exe: None,
        },
        &limits(),
    );
    assert_eq!(find(&usage, "config").files, 1);
    assert!(usage.total_bytes() < 100_000, "{}", usage.total_bytes());
}

#[test]
fn a_plugins_dir_inside_the_cache_is_not_counted_twice() {
    let root = tempfile::tempdir().expect("tempdir");
    let paths = Paths::under(root.path());
    let plugins = paths.cache_dir.join("plugins");
    put(&plugins.join("p.wasm"), 10_000);
    let usage = scan(
        &Inputs {
            paths,
            plugins_dir: Some(plugins),
            exe: None,
        },
        &limits(),
    );
    assert_eq!(usage.total_files(), 1);
    assert_eq!(find(&usage, "cache").files, 1);
}

#[test]
fn a_cut_scan_flags_the_category_it_cut_and_the_ones_it_never_reached() {
    let root = tempfile::tempdir().expect("tempdir");
    let paths = Paths::under(root.path());
    for i in 0..40 {
        put(&paths.cache_dir.join(format!("f{i}")), 10);
    }
    put(&paths.config_file, 10);
    let usage = scan(
        &Inputs {
            paths,
            plugins_dir: None,
            exe: None,
        },
        &Limits {
            max_entries: 5,
            ..limits()
        },
    );
    assert!(usage.partial);
    assert!(find(&usage, "cache").partial);
    assert!(find(&usage, "cache").files <= 5);
}

#[test]
fn a_deleted_and_replaced_binary_resolves_to_the_new_file() {
    let root = tempfile::tempdir().expect("tempdir");
    let exe = root.path().join("pled");
    put(&exe, 10);
    let named = root.path().join("pled (deleted)");
    assert_eq!(
        super::layout::resolve_exe(&named),
        fs::canonicalize(&exe).expect("canonical")
    );
}
