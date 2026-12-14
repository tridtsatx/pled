use super::*;

fn cat(id: &str, bytes: u64, files: u64, reclaimable: u64) -> DiskCategory {
    DiskCategory {
        id: id.into(),
        bytes,
        files,
        reclaimable,
        ..DiskCategory::default()
    }
}

#[test]
fn totals_sum_the_categories_and_reclaimable_finds_by_id() {
    let usage = DiskUsage {
        categories: vec![cat(DISK_CACHE, 10, 2, 10), cat(DISK_LOGS, 5, 1, 3)],
        ..DiskUsage::default()
    };
    assert_eq!(usage.total_bytes(), 15);
    assert_eq!(usage.total_files(), 3);
    assert_eq!(usage.reclaimable(DISK_LOGS), 3);
    assert_eq!(usage.reclaimable("nope"), 0);
}

#[test]
fn human_bytes_picks_the_unit() {
    assert_eq!(human_bytes(0), "0 B");
    assert_eq!(human_bytes(1023), "1023 B");
    assert_eq!(human_bytes(1536), "1.5 KiB");
    assert_eq!(human_bytes(5 * 1024 * 1024), "5.0 MiB");
}

#[test]
fn the_two_action_ids_are_listed() {
    assert!(DISK_CATEGORY_IDS.contains(&DISK_CACHE));
    assert!(DISK_CATEGORY_IDS.contains(&DISK_LOGS));
}
