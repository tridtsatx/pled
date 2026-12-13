use pled_harness_image::{InlineImage, PreviewCell};

use super::*;

fn image(cols: u16, rows: u16) -> InlineImage {
    InlineImage {
        cols,
        rows,
        cells: vec![vec![PreviewCell::default(); cols as usize]; rows as usize],
    }
}

fn key(hash: &str, cols: u16, rows: u16) -> ImageKey {
    ImageKey::stored(hash, cols, rows)
}

fn ok(cols: u16, rows: u16) -> DecodeResult {
    Ok(image(cols, rows))
}

#[test]
fn a_miss_records_one_want_and_decodes_nothing() {
    let mut cache = ImageCellCache::default();
    for _ in 0..3 {
        assert!(matches!(cache.lookup(&key("h", 10, 5)), Lookup::Pending));
    }
    assert_eq!(cache.take_wants(), vec![key("h", 10, 5)]);
    assert!(cache.take_wants().is_empty(), "taking drains");
    assert!(cache.is_empty());
}

#[test]
fn a_hit_is_served_without_a_want() {
    let mut cache = ImageCellCache::default();
    cache.insert(key("h", 10, 5), ok(10, 5));
    for _ in 0..3 {
        assert!(matches!(cache.lookup(&key("h", 10, 5)), Lookup::Ready(_)));
    }
    cache.want(&key("h", 10, 5));
    assert!(cache.take_wants().is_empty());
    assert_eq!(cache.len(), 1);
}

/// A chip's size comes from the file's metadata, asked for once per source —
/// never through a decode.
#[test]
fn a_size_is_asked_once_and_kept() {
    let mut cache = ImageCellCache::default();
    let src = ImageSrc::Stored("h".into());
    assert_eq!(cache.size_of(&src), None);
    for _ in 0..3 {
        cache.want_size(&src);
    }
    assert_eq!(cache.take_size_wants(), vec![src.clone()]);
    assert!(cache.take_wants().is_empty(), "no decode for a size");
    cache.want_size(&src);
    assert!(cache.take_size_wants().is_empty(), "asked already");
    cache.set_size(&src, Some(214 * 1024));
    assert_eq!(cache.size_of(&src), Some(214 * 1024));
    // A file gone: nothing to show, and it is not asked again.
    let gone = ImageSrc::Stored("gone".into());
    cache.want_size(&gone);
    cache.take_size_wants();
    cache.set_size(&gone, None);
    assert_eq!(cache.size_of(&gone), None);
    cache.want_size(&gone);
    assert!(cache.take_size_wants().is_empty());
}

#[test]
fn the_size_of_a_file_is_its_metadata() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("p.png");
    std::fs::write(&path, vec![0u8; 1234]).expect("write");
    assert_eq!(file_size(&ImageSrc::File(path)), Some(1234));
    assert_eq!(file_size(&ImageSrc::File(dir.path().join("absent"))), None);
}

#[test]
fn different_width_is_a_different_entry() {
    let mut cache = ImageCellCache::default();
    cache.insert(key("h", 10, 5), ok(10, 5));
    assert!(matches!(cache.lookup(&key("h", 20, 5)), Lookup::Pending));
    cache.insert(key("h", 20, 5), ok(20, 5));
    assert_eq!(cache.len(), 2);
}

#[test]
fn a_file_and_a_stored_image_are_different_sources() {
    let mut cache = ImageCellCache::default();
    let file = ImageKey {
        src: ImageSrc::File("/tmp/paste.png".into()),
        cols: 4,
        rows: 2,
    };
    cache.insert(file.clone(), ok(4, 2));
    assert!(matches!(cache.lookup(&file), Lookup::Ready(_)));
    assert!(matches!(cache.lookup(&key("h", 4, 2)), Lookup::Pending));
    assert_eq!(file.hash(), None);
    assert_eq!(key("h", 4, 2).hash(), Some("h"));
}

#[test]
fn wants_are_bounded() {
    let mut cache = ImageCellCache::default();
    for i in 0..MAX_WANTS * 2 {
        cache.lookup(&key(&format!("h{i}"), 4, 2));
    }
    assert_eq!(cache.take_wants().len(), MAX_WANTS);
}

#[test]
fn entry_cap_evicts_least_recently_used() {
    let mut cache = ImageCellCache::default();
    for i in 0..MAX_ENTRIES {
        cache.insert(key(&format!("h{i}"), 4, 2), ok(4, 2));
    }
    // Touch h0 so h1 becomes the oldest.
    assert!(matches!(cache.lookup(&key("h0", 4, 2)), Lookup::Ready(_)));
    cache.insert(key("new", 4, 2), ok(4, 2));
    assert_eq!(cache.len(), MAX_ENTRIES);
    assert!(
        matches!(cache.lookup(&key("h1", 4, 2)), Lookup::Pending),
        "h1 should have been evicted"
    );
    assert!(
        matches!(cache.lookup(&key("h0", 4, 2)), Lookup::Ready(_)),
        "h0 was recently used"
    );
}

#[test]
fn byte_cap_is_enforced() {
    let mut cache = ImageCellCache::default();
    // 400 x 400 cells x 6 bytes = 960 KB each: five exceed 4 MB.
    for i in 0..8 {
        cache.insert(key(&format!("big{i}"), 400, 400), ok(400, 400));
    }
    assert!(cache.bytes() <= MAX_BYTES, "{}", cache.bytes());
    assert!(cache.len() < 8);
}

#[test]
fn failures_are_kept_so_they_are_not_retried_and_clear_resets() {
    let mut cache = ImageCellCache::default();
    cache.lookup(&key("x", 4, 2));
    cache.insert(key("x", 4, 2), Err("gone".into()));
    assert!(
        cache.take_wants().is_empty(),
        "the finished want is dropped"
    );
    assert!(matches!(cache.lookup(&key("x", 4, 2)), Lookup::Failed(err) if err == "gone"));
    assert!(
        cache.take_wants().is_empty(),
        "a failure asks for no decode"
    );
    assert_eq!(cache.bytes(), 0);
    cache.insert(key("y", 4, 2), ok(4, 2));
    cache.clear();
    assert!(cache.is_empty());
    assert_eq!(cache.bytes(), 0);
}

#[test]
fn a_key_keeps_its_id_and_ids_never_repeat() {
    let mut a = ImageCellCache::default();
    let mut b = ImageCellCache::default();
    let id = a.placement_id(&key("h", 10, 5));
    assert_ne!(id, 0);
    assert_eq!(a.placement_id(&key("h", 10, 5)), id);
    assert_eq!(a.key_of(id), Some(&key("h", 10, 5)));
    let other = a.placement_id(&key("h", 20, 5));
    assert_ne!(other, id, "another size is another image");
    // Another cache never hands out an id this one did.
    let in_b = b.placement_id(&key("h", 10, 5));
    assert_ne!(in_b, id);
    assert_eq!(b.key_of(id), None);
    assert!(a.has_ids() && b.has_ids());
    assert!(ImageCellCache::default().key_of(id).is_none());
    // Clearing the cells keeps the ids: cached lines still carry them.
    a.clear();
    assert_eq!(a.key_of(id), Some(&key("h", 10, 5)));
}

#[test]
fn the_id_map_is_capped_and_reports_starting_over() {
    let mut cache = ImageCellCache::default();
    let first = cache.placement_id(&key("h0", 4, 2));
    for i in 1..MAX_IDS {
        cache.placement_id(&key(&format!("h{i}"), 4, 2));
    }
    assert!(!cache.take_ids_reset());
    let past = cache.placement_id(&key("past", 4, 2));
    assert!(cache.take_ids_reset(), "the overflow is reported once");
    assert!(!cache.take_ids_reset());
    assert_eq!(cache.key_of(first), None);
    assert_eq!(cache.key_of(past), Some(&key("past", 4, 2)));
}

#[test]
fn settings_split_what_lines_depend_on_from_what_the_pass_reads() {
    let base = ImageSettings::default();
    let mut live = base;
    live.live = 1;
    live.truecolor = false;
    live.protocol = Some(GraphicsProtocol::Sixel);
    assert_eq!(base.line_key(), live.line_key());
    let mut narrow = base;
    narrow.max_cols = 40;
    assert_ne!(base.line_key(), narrow.line_key());
    let mut off = base;
    off.protocol = None;
    assert!(!off.pictures());
    let mut blocks_off = base;
    blocks_off.halfblocks = false;
    assert!(!blocks_off.pictures(), "half blocks only, and they are off");
    blocks_off.protocol = Some(GraphicsProtocol::Kitty);
    assert!(blocks_off.pictures());
}

#[test]
fn jobs_are_claimed_once_and_bounded() {
    let mut jobs = InlineImageJobs::default();
    assert!(jobs.start(&key("a", 4, 2)));
    assert!(!jobs.start(&key("a", 4, 2)), "already running");
    for i in 1..MAX_IN_FLIGHT {
        assert!(jobs.start(&key(&format!("b{i}"), 4, 2)));
    }
    assert!(!jobs.start(&key("over", 4, 2)), "pool full");
    assert!(jobs.finish(&key("a", 4, 2)));
    assert!(!jobs.finish(&key("a", 4, 2)));
    assert!(jobs.start(&key("over", 4, 2)));
}
