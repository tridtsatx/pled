use super::*;

fn key(hash: &str, rows: (u16, u16)) -> PayloadKey {
    PayloadKey {
        image: ImageKey::stored(hash, 20, 5),
        proto: GraphicsProtocol::Sixel,
        rows,
        cell: CellPx::FALLBACK,
        id: 0,
    }
}

fn boxed() -> Arc<BoxImage> {
    Arc::new(BoxImage {
        cols: 1,
        rows: 1,
        cell: CellPx::FALLBACK,
        rgba: image::RgbaImage::new(10, 20),
    })
}

fn graphics() -> Graphics {
    Graphics::new(GraphicsProtocol::Sixel, CellPx::FALLBACK)
}

#[test]
fn a_miss_is_one_want_and_jobs_are_bounded() {
    let mut gfx = graphics();
    for _ in 0..3 {
        assert!(matches!(gfx.payload(&key("a", (0, 5))), Payload::Pending));
    }
    for i in 0..MAX_IN_FLIGHT + 2 {
        gfx.payload(&key(&format!("b{i}"), (0, 5)));
    }
    let jobs = gfx.take_jobs();
    assert_eq!(jobs.len(), MAX_IN_FLIGHT);
    assert_eq!(jobs[0].key, key("a", (0, 5)), "oldest first");
    assert!(jobs.iter().all(|job| job.boxed.is_none()));
    assert_eq!(gfx.in_flight(), MAX_IN_FLIGHT);
    // Running jobs are not asked for again; the rest wait their turn.
    assert!(matches!(gfx.payload(&key("a", (0, 5))), Payload::Pending));
    assert!(gfx.take_jobs().is_empty(), "the pool is full");
}

#[test]
fn a_finished_payload_is_served_and_its_box_rides_the_next_crop() {
    let mut gfx = graphics();
    gfx.payload(&key("a", (0, 5)));
    let job = gfx.take_jobs().remove(0);
    gfx.finish(job.key, Ok((boxed(), Arc::new("SIXEL".to_string()))));
    assert_eq!(gfx.in_flight(), 0);
    assert!(matches!(gfx.payload(&key("a", (0, 5))), Payload::Ready(p) if *p == "SIXEL"));
    // Another crop of the same image at the same size reuses the box.
    gfx.payload(&key("a", (2, 5)));
    let job = gfx.take_jobs().remove(0);
    assert!(job.boxed.is_some(), "no second decode");
}

#[test]
fn a_failure_is_kept_and_not_retried() {
    let mut gfx = graphics();
    gfx.payload(&key("x", (0, 5)));
    let job = gfx.take_jobs().remove(0);
    gfx.finish(job.key, Err("gone".into()));
    assert!(matches!(gfx.payload(&key("x", (0, 5))), Payload::Failed));
    assert!(gfx.take_jobs().is_empty());
}

#[test]
fn payloads_are_capped_by_count_and_bytes() {
    let mut gfx = graphics();
    for i in 0..MAX_PAYLOADS + 5 {
        let k = key(&format!("p{i}"), (0, 5));
        gfx.payload(&k);
        gfx.take_jobs();
        gfx.finish(k, Ok((boxed(), Arc::new("x".repeat(10)))));
    }
    assert!(
        matches!(gfx.payload(&key("p0", (0, 5))), Payload::Pending),
        "evicted"
    );
    let big = key("big", (0, 5));
    gfx.payload(&big);
    gfx.take_jobs();
    gfx.finish(
        big.clone(),
        Ok((boxed(), Arc::new("x".repeat(MAX_PAYLOAD_BYTES)))),
    );
    assert!(
        matches!(gfx.payload(&big), Payload::Ready(_)),
        "the newest stays"
    );
    let recent = key(&format!("p{}", MAX_PAYLOADS + 4), (0, 5));
    assert!(
        matches!(gfx.payload(&recent), Payload::Pending),
        "pushed out by bytes"
    );
}

#[test]
fn wants_of_an_old_frame_are_dropped() {
    let mut gfx = graphics();
    gfx.payload(&key("scrolled-past", (1, 5)));
    gfx.prefetch(key("scrolled-past", (2, 5)));
    gfx.clear_wants();
    assert!(gfx.take_jobs().is_empty());
}

#[test]
fn prefetches_only_take_the_room_the_frame_leaves() {
    let mut gfx = graphics();
    gfx.prefetch(key("a", (2, 5)));
    gfx.payload(&key("a", (1, 5)));
    gfx.prefetch(key("a", (1, 5))); // already wanted: not twice
    gfx.prefetch(key("a", (0, 5)));
    let jobs = gfx.take_jobs();
    let rows: Vec<(u16, u16)> = jobs.iter().map(|job| job.key.rows).collect();
    assert_eq!(rows, vec![(1, 5), (2, 5)], "the visible crop first");
    // The pool is full: the last prefetch waits, then gets its turn.
    for job in jobs {
        gfx.finish(job.key, Ok((boxed(), Arc::new("x".into()))));
    }
    let rows: Vec<(u16, u16)> = gfx.take_jobs().iter().map(|job| job.key.rows).collect();
    assert_eq!(rows, vec![(0, 5)]);
    // An encoded crop is not prefetched again.
    gfx.prefetch(key("a", (2, 5)));
    assert!(gfx.take_jobs().is_empty());
}

#[test]
fn a_new_cell_size_drops_what_was_encoded_for_the_old_one() {
    let mut gfx = graphics();
    let k = key("a", (0, 5));
    gfx.payload(&k);
    gfx.take_jobs();
    gfx.finish(k.clone(), Ok((boxed(), Arc::new("x".into()))));
    gfx.set_cell(CellPx::FALLBACK);
    assert!(
        matches!(gfx.payload(&k), Payload::Ready(_)),
        "same size keeps it"
    );
    gfx.set_cell(CellPx { w: 9, h: 18 });
    assert!(matches!(gfx.payload(&k), Payload::Pending));
    assert_eq!(gfx.cell, CellPx { w: 9, h: 18 });
}

#[test]
fn kitty_images_are_trimmed_least_recently_drawn_first() {
    let mut gfx = graphics();
    let image = |n: u16| ImageKey::stored("k", n, 1);
    for id in 1..=4 {
        gfx.kitty_add(id, image(id as u16));
    }
    assert!(gfx.kitty_holds(1, &image(1)), "1 is now the newest");
    assert!(!gfx.kitty_holds(2, &image(9)), "other pixels under the id");
    let drawn: HashSet<u32> = [3].into_iter().collect();
    gfx.kitty_trim(1, &drawn);
    // 2 went with the mismatch; 4 is the oldest not drawn, then 1; 3 is drawn.
    let held: Vec<u32> = gfx.kitty.iter().map(|(id, _)| *id).collect();
    assert_eq!(held, vec![3]);
    assert_eq!(
        gfx.take_plan().kitty,
        vec![
            pled_harness_image::kitty::delete(4),
            pled_harness_image::kitty::delete(1)
        ]
    );
    gfx.kitty_drop_all();
    assert!(gfx.kitty.is_empty());
    assert_eq!(
        gfx.take_plan().kitty,
        vec![pled_harness_image::kitty::delete(3)]
    );
    gfx.kitty_add(7, image(7));
    gfx.screen_lost();
    assert!(gfx.kitty.is_empty() && gfx.on_screen.is_empty());
}
