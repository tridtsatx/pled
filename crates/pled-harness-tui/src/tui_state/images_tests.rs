use pled_harness_types::{Config, ImageRef};
use tempfile::TempDir;

use super::*;
use crate::clipboard_read::PastedImages;
use crate::state::AppState;

fn make_state() -> AppState {
    AppState::new(Config::default(), "1.0.0".to_string(), 80, 24)
}

fn state_with_one_image() -> (AppState, TempDir, usize, std::path::PathBuf) {
    let tmp = TempDir::new().unwrap();
    let mut state = make_state();
    state.pasted_images = PastedImages::new_in(tmp.path().to_path_buf());
    let rec = state.pasted_images.create_image_file(b"png").unwrap();
    (state, tmp, rec.token, rec.path)
}

#[test]
fn test_resolve_rewrites_token_to_at_path_and_collects_source() {
    let tmp = TempDir::new().unwrap();
    let mut images = PastedImages::new_in(tmp.path().to_path_buf());
    let rec = images.create_image_file(b"png").unwrap();

    let text = format!("look at {} please", rec.token_label());
    let (out, sources) = resolve_image_tokens(&images, &text);

    assert_eq!(out, format!("look at @{} please", rec.path.display()));
    assert_eq!(sources.len(), 1);
    match &sources[0] {
        ImageSource::Path(p) => assert_eq!(p, &rec.path),
        other => panic!("expected ImageSource::Path, got {other:?}"),
    }
}

#[test]
fn test_resolve_leaves_unknown_or_malformed_tokens_literal() {
    let tmp = TempDir::new().unwrap();
    let images = PastedImages::new_in(tmp.path().to_path_buf());

    for text in [
        "see [Image 9] here".to_string(),  // no such record
        "see [Image ] here".to_string(),   // no digits
        "see [Image 1x] here".to_string(), // digits but no bracket
        "see [Image 1]x".to_string(),      // token with no record either way
    ] {
        let (out, sources) = resolve_image_tokens(&images, &text);
        assert_eq!(out, text);
        assert!(sources.is_empty());
    }
}

#[test]
fn test_resolve_orders_sources_by_first_appearance_and_dedupes() {
    let tmp = TempDir::new().unwrap();
    let mut images = PastedImages::new_in(tmp.path().to_path_buf());
    let rec1 = images.create_image_file(b"a").unwrap();
    let rec2 = images.create_image_file(b"b").unwrap();

    let text = format!(
        "{} and {} and {}",
        rec2.token_label(),
        rec1.token_label(),
        rec2.token_label()
    );
    let (out, sources) = resolve_image_tokens(&images, &text);

    assert_eq!(
        out,
        format!(
            "@{} and @{} and @{}",
            rec2.path.display(),
            rec1.path.display(),
            rec2.path.display()
        )
    );
    assert_eq!(sources.len(), 2);
    match (&sources[0], &sources[1]) {
        (ImageSource::Path(a), ImageSource::Path(b)) => {
            assert_eq!(a, &rec2.path);
            assert_eq!(b, &rec1.path);
        }
        _ => panic!("expected two ImageSource::Path"),
    }
}

#[test]
fn test_token_label_does_not_prefix_collide() {
    // `[Image 1]` must not match literal text `[Image 12]` — the closing
    // bracket is part of the needle.
    let tmp = TempDir::new().unwrap();
    let mut images = PastedImages::new_in(tmp.path().to_path_buf());
    let rec = images.create_image_file(b"png").unwrap();
    assert_eq!(rec.token_label(), "[Image 1]");

    let (out, sources) = resolve_image_tokens(&images, "look [Image 12] ok");
    assert_eq!(out, "look [Image 12] ok");
    assert!(sources.is_empty());
}

#[test]
fn test_live_pasted_images_and_strip_rows() {
    let (mut state, _tmp, token, _path) = state_with_one_image();
    state.input.text = format!("look [Image {token}] please");
    assert_eq!(state.live_pasted_images().len(), 1);
    assert_eq!(state.image_strip_rows(), STRIP_ROWS.min(STRIP_MAX_ROWS));

    // Token removed from input -> no live images, no strip.
    state.input.text = "look elsewhere".to_string();
    assert!(state.live_pasted_images().is_empty());
    assert_eq!(state.image_strip_rows(), 0);

    // Submitted record is not live even while its token lingers.
    state.input.text = format!("again [Image {token}]");
    let text = state.input.text.clone();
    state.pasted_images.mark_submitted(&text);
    assert!(state.live_pasted_images().is_empty());
    assert_eq!(state.image_strip_rows(), 0);
}

#[test]
fn test_strip_rows_zero_when_images_disabled() {
    let (mut state, _tmp, token, _path) = state_with_one_image();
    state.config.ui.images = "off".to_string();
    state.input.text = format!("look [Image {token}]");
    assert_eq!(state.image_strip_rows(), 0);
}

#[test]
fn test_strip_rows_zero_when_thumbnails_are_off() {
    let (mut state, _tmp, token, _path) = state_with_one_image();
    state.input.text = format!("look [Image {token}]");
    state.config.ui.image_thumbnails = false;
    assert_eq!(state.image_strip_rows(), 0);
    // Half blocks only, and half blocks are off: nothing to draw a thumb with.
    state.config.ui.image_thumbnails = true;
    state.config.ui.images = "halfblocks".to_string();
    state.config.ui.image_halfblocks = false;
    assert_eq!(state.image_strip_rows(), 0);
    state.config.ui.images = "sixel".to_string();
    assert_eq!(state.image_strip_rows(), STRIP_ROWS.min(STRIP_MAX_ROWS));
}

#[test]
fn image_settings_follow_the_config_and_the_detected_protocol() {
    let mut state = make_state();
    state.graphics.detected = GraphicsProtocol::Sixel;
    let settings = state.image_settings();
    assert_eq!(settings.protocol, Some(GraphicsProtocol::Sixel));
    assert_eq!(
        (settings.max_cols, settings.max_rows, settings.live),
        (100, 20, 8)
    );
    assert!(settings.halfblocks && !settings.show_path);

    state.config.ui.images = "kitty".to_string();
    assert_eq!(
        state.image_settings().protocol,
        Some(GraphicsProtocol::Kitty)
    );
    state.config.ui.images = "off".to_string();
    assert_eq!(state.image_settings().protocol, None);

    state.config.ui.images = "auto".to_string();
    state.config.ui.ascii_only = true;
    state.sync_render_context();
    assert_eq!(
        state.image_settings().protocol,
        None,
        "ASCII draws chips only"
    );
}

/// Inside tmux an explicit kitty (or iTerm2) setting would print placeholder
/// boxes: half blocks are drawn, and a notice says so once.
#[test]
fn a_protocol_the_multiplexer_drops_is_drawn_as_half_blocks_with_one_notice() {
    let mut state = make_state();
    state.graphics.detected = GraphicsProtocol::HalfBlocks;
    state.graphics.multiplexer = true;
    let now = std::time::Instant::now();
    for asked in ["kitty", "iterm2"] {
        state.config.ui.images = asked.to_string();
        assert_eq!(
            state.image_settings().protocol,
            Some(GraphicsProtocol::HalfBlocks),
            "{asked}"
        );
    }
    // Sixel is left to the multiplexer (tmux 3.4+ draws it).
    state.config.ui.images = "sixel".to_string();
    assert_eq!(
        state.image_settings().protocol,
        Some(GraphicsProtocol::Sixel)
    );
    state.note_image_downgrade(now);
    assert!(state.toasts.is_empty(), "nothing downgraded, nothing said");

    state.config.ui.images = "kitty".to_string();
    state.note_image_downgrade(now);
    assert_eq!(state.toasts.len(), 1);
    assert!(
        state.toasts[0].title.contains("kitty"),
        "{}",
        state.toasts[0].title
    );
    state.config.ui.images = "iterm2".to_string();
    state.apply_runtime_config("ui.images");
    assert_eq!(state.toasts.len(), 1, "said once per process");

    // Outside a multiplexer the setting is honoured.
    state.graphics.multiplexer = false;
    state.config.ui.images = "kitty".to_string();
    assert_eq!(
        state.image_settings().protocol,
        Some(GraphicsProtocol::Kitty)
    );
}

fn item(seq: u64, kind: TranscriptKind) -> pled_harness_types::TranscriptItem {
    pled_harness_types::TranscriptItem {
        seq,
        agent: pled_harness_types::AgentId::main(),
        ts_ms: seq,
        kind,
    }
}

fn image_ref(hash: &str) -> ImageRef {
    ImageRef {
        hash: hash.to_string(),
        mime: "image/png".into(),
        width: Some(10),
        height: Some(10),
        name: None,
    }
}

#[test]
fn a_user_message_pairs_with_the_images_row_after_it() {
    let now = std::time::Instant::now();
    let mut transcript = Transcript::new(50);
    transcript.upsert(
        item(
            4,
            TranscriptKind::User {
                text: "look".into(),
            },
        ),
        now,
    );
    assert!(attached_images(&transcript.cells, 0).is_none());
    let version = transcript.cells[0].version;
    transcript.upsert(
        item(
            5,
            TranscriptKind::Images {
                images: vec![image_ref("a")],
            },
        ),
        now,
    );
    assert_eq!(
        transcript.cells[0].version,
        version.wrapping_add(1),
        "the user row is drawn again without its bottom row"
    );
    assert_eq!(
        attached_images(&transcript.cells, 0).map(<[_]>::len),
        Some(1)
    );
    assert!(
        attached_images(&transcript.cells, 1).is_none(),
        "not a user row"
    );

    // An images row that is not the next seq belongs to no message.
    transcript.upsert(
        item(
            7,
            TranscriptKind::User {
                text: "again".into(),
            },
        ),
        now,
    );
    transcript.upsert(
        item(
            9,
            TranscriptKind::Images {
                images: vec![image_ref("b")],
            },
        ),
        now,
    );
    assert!(attached_images(&transcript.cells, 2).is_none());
}

#[test]
fn the_newest_images_are_counted_from_the_end() {
    let now = std::time::Instant::now();
    let mut transcript = Transcript::new(50);
    for (seq, hashes) in [(1, vec!["a", "b"]), (3, vec!["c"]), (5, vec!["b", "d"])] {
        transcript.upsert(
            item(
                seq,
                TranscriptKind::Images {
                    images: hashes.into_iter().map(image_ref).collect(),
                },
            ),
            now,
        );
    }
    assert_eq!(transcript.newest_image_hashes(3), vec!["d", "b", "c"]);
    assert_eq!(transcript.newest_image_hashes(10), vec!["d", "b", "c", "a"]);
    assert!(transcript.newest_image_hashes(0).is_empty());
}

#[test]
fn settings_the_lines_depend_on_drop_the_line_cache() {
    let mut transcript = Transcript::new(50);
    let settings = ImageSettings::default();
    transcript.render.set_images(settings);
    let generation = transcript.render.cache.generation();
    let mut live = settings;
    live.live = 2;
    live.protocol = Some(GraphicsProtocol::Kitty);
    transcript.render.set_images(live);
    assert_eq!(
        transcript.render.cache.generation(),
        generation,
        "read by the pass only"
    );
    let mut narrow = live;
    narrow.max_cols = 30;
    transcript.render.set_images(narrow);
    assert_ne!(transcript.render.cache.generation(), generation);
    assert_eq!(transcript.render.images.settings, narrow);
}
