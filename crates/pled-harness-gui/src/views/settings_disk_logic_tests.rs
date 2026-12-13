use pled_harness_types::{DiskCategory, DiskUsage};

use super::*;

fn cat(id: &str, label: &str, bytes: u64, files: u64) -> DiskCategory {
    DiskCategory {
        id: id.into(),
        label: label.into(),
        path: format!("/p/{id}"),
        bytes,
        files,
        ..DiskCategory::default()
    }
}

fn usage(categories: Vec<DiskCategory>) -> DiskUsage {
    DiskUsage {
        categories,
        ..DiskUsage::default()
    }
}

fn ids<'a>(list: &[&'a DiskCategory]) -> Vec<&'a str> {
    list.iter().map(|c| c.id.as_str()).collect()
}

#[test]
fn size_sort_puts_the_biggest_first_and_hides_the_empty() {
    let u = usage(vec![
        cat("program", "Program", 100, 1),
        cat("sessions", "Sessions", 900, 3),
        cat("images", "Images", 0, 0),
        cat("cache", "Cache", 100, 5),
    ]);
    // Equal sizes keep the wire order, so a refresh never swaps them.
    assert_eq!(
        ids(&sorted(&u, DiskSort::Size)),
        ["sessions", "program", "cache"]
    );
    assert_eq!(
        ids(&sorted(&u, DiskSort::Files)),
        ["cache", "sessions", "program"]
    );
    assert_eq!(
        ids(&sorted(&u, DiskSort::Name)),
        ["cache", "program", "sessions"]
    );
}

#[test]
fn an_empty_part_that_was_cut_short_still_shows() {
    let mut cut = cat("logs", "Logs", 0, 0);
    cut.partial = true;
    let u = usage(vec![cut]);
    assert_eq!(sorted(&u, DiskSort::Size).len(), 1);
}

#[test]
fn colours_follow_the_wire_position_not_the_sort() {
    assert_eq!(color_index("program"), 0);
    assert_eq!(color_index("cache"), 6);
    let last = DISK_CATEGORY_IDS.len() - 1;
    assert_eq!(color_index("other"), last);
    assert_eq!(color_index("from-a-newer-daemon"), last);
}

#[test]
fn home_shortens_to_a_tilde_only_on_a_path_boundary() {
    let home = Some("/home/me");
    assert_eq!(shorten_path("/home/me/.cache/pled", home), "~/.cache/pled");
    assert_eq!(shorten_path("/home/me", home), "~");
    assert_eq!(shorten_path("/home/ment/x", home), "/home/ment/x");
    assert_eq!(shorten_path("/usr/bin/pled", home), "/usr/bin/pled");
    assert_eq!(shorten_path("/home/me/x", Some("/home/me/")), "~/x");
    assert_eq!(shorten_path("/home/me/x", None), "/home/me/x");
    assert_eq!(shorten_path("/home/me/x", Some("")), "/home/me/x");
}

#[test]
fn sizes_and_counts_read_plainly_and_mark_lower_bounds() {
    assert_eq!(size_text(1536, false), "1.5 KiB");
    assert_eq!(size_text(1536, true), "≥ 1.5 KiB");
    assert_eq!(files_text(1, false), "1 file");
    assert_eq!(files_text(0, false), "0 files");
    assert_eq!(files_text(1_204_000, false), "1,204,000 files");
    assert_eq!(files_text(999, true), "≥ 999 files");
}

#[test]
fn the_headline_sums_and_flags_a_cut_scan() {
    let mut u = usage(vec![cat("a", "A", 1024, 2), cat("b", "B", 1024, 3)]);
    assert_eq!(total_line(&u), "2.0 KiB in 5 files");
    assert!(partial_hint(&u).is_none());
    u.partial = true;
    assert_eq!(total_line(&u), "≥ 2.0 KiB in ≥ 5 files");
    assert!(partial_hint(&u).is_some());
}

#[test]
fn free_space_says_how_full_the_disk_is() {
    let mut u = usage(vec![]);
    assert_eq!(free_line(&u), None);
    u.free_bytes = Some(25 * 1024 * 1024 * 1024);
    assert_eq!(free_line(&u).as_deref(), Some("25.0 GiB free"));
    u.disk_bytes = Some(100 * 1024 * 1024 * 1024);
    assert_eq!(
        free_line(&u).as_deref(),
        Some("25.0 GiB free of 100.0 GiB (75% used)")
    );
}

#[test]
fn the_scan_age_reads_from_the_clock() {
    let mut u = usage(vec![]);
    u.scanned_at_ms = 10_000_000;
    assert_eq!(scanned_line(&u, 10_030_000), "Scanned just now");
    assert_eq!(
        scanned_line(&u, 10_000_000 + 5 * 60_000),
        "Scanned 5 min ago"
    );
}

#[test]
fn the_actions_name_what_they_free_and_ask_twice() {
    assert_eq!(DiskAction::ClearCache.label(0), "Clear cache");
    assert_eq!(DiskAction::ClearCache.label(2048), "Clear cache (2.0 KiB)");
    assert_eq!(DiskAction::DeleteOldLogs.label(0), "Delete old logs");
    assert!(
        DiskAction::ClearCache
            .confirm_label()
            .starts_with("Click again")
    );
    let mut cache = cat("cache", "Cache", 10, 1);
    cache.reclaimable = 10;
    let u = usage(vec![cache]);
    assert_eq!(reclaimable(&u, DiskAction::ClearCache), 10);
    assert_eq!(reclaimable(&u, DiskAction::DeleteOldLogs), 0);
}

#[test]
fn the_bar_fills_the_width_and_keeps_a_tiny_part_visible() {
    let big = cat("sessions", "Sessions", 1_000_000, 1);
    let tiny = cat("logs", "Logs", 10, 1);
    let shown = [&big, &tiny];
    let fractions = bar_fractions(&shown, 400.0);
    assert_eq!(fractions.len(), 2);
    assert!((fractions.iter().sum::<f32>() - 1.0).abs() < 1e-4);
    assert!(fractions[1] * 400.0 >= BAR_MIN_SEGMENT_PX - 1e-3);
    assert!(bar_fractions(&shown, 0.0).is_empty());
    assert!(bar_fractions(&[], 400.0).is_empty());
}

#[test]
fn at_a_width_too_small_for_every_part_they_share_it_evenly() {
    let parts: Vec<DiskCategory> = (0..10).map(|i| cat("x", "X", 1_000 * (i + 1), 1)).collect();
    let shown: Vec<&DiskCategory> = parts.iter().collect();
    let fractions = bar_fractions(&shown, 20.0);
    assert_eq!(fractions.len(), 10);
    assert!(fractions.iter().all(|f| (f - 0.1).abs() < 1e-4));
}
