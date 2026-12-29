use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use pled_harness_app::at_complete::AtCandidate;
use pled_harness_app::file_index::FileIndex;

use super::chips::{
    AttachmentList, MAX_ATTACHMENTS, MAX_QUEUED_STEERS, QueuedSteerList, detect_image_mime,
    format_file_meta, format_image_meta, parse_image_dimensions,
};
use super::logic::{
    CommandAccept, ESC_DOUBLE_PRESS_WINDOW, EscStopDecision, InputMode, MAX_POPUP_ITEMS, ModeTone,
    Trigger, TriggerKind, apply_mention_completion, can_submit, command_accept_behavior,
    detect_trigger, filter_commands, fuzzy_match_highlights, highlight_file_candidates, input_mode,
    mention_popup_limit, mode_tone, mode_warning_tint, rank_file_candidates, split_candidate_path,
    step_esc_stop, step_popup_selection,
};
use super::menus::{ActiveMenuSnapshot, build_mention_snapshot};
use super::trigger_state::TriggerMenuState;
use super::types::{ComposerCommand, ComposerEvent, ComposerImage, FileCandidates};

fn sample_commands() -> Vec<ComposerCommand> {
    vec![
        ComposerCommand {
            name: "model".to_owned(),
            usage: "/model".to_owned(),
            help: "pick model".to_owned(),
            is_skill: false,
        },
        ComposerCommand {
            name: "mode".to_owned(),
            usage: "/mode".to_owned(),
            help: "switch permission mode".to_owned(),
            is_skill: false,
        },
        ComposerCommand {
            name: "export".to_owned(),
            usage: "/export [path]".to_owned(),
            help: "save transcript as markdown".to_owned(),
            is_skill: false,
        },
        ComposerCommand {
            name: "rust-review".to_owned(),
            usage: "/rust-review".to_owned(),
            help: "skill: audit rust crates".to_owned(),
            is_skill: true,
        },
    ]
}

fn synthetic_png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(24);
    bytes.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    bytes.extend_from_slice(&13u32.to_be_bytes());
    bytes.extend_from_slice(b"IHDR");
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes
}

#[test]
fn detects_slash_and_at_triggers_at_caret() {
    assert_eq!(
        detect_trigger("/", 1),
        Some(Trigger {
            kind: TriggerKind::Slash,
            query: String::new(),
            from: 0,
            to: 1,
        })
    );
    assert_eq!(
        detect_trigger("/mcp:git:log", 12),
        Some(Trigger {
            kind: TriggerKind::Slash,
            query: "mcp:git:log".to_owned(),
            from: 0,
            to: 12,
        })
    );
    // Space ends slash trigger.
    assert_eq!(detect_trigger("/model opus", 11), None);
    // Caret inside first token still triggers slash.
    assert_eq!(
        detect_trigger("/model opus", 4),
        Some(Trigger {
            kind: TriggerKind::Slash,
            query: "mod".to_owned(),
            from: 0,
            to: 4,
        })
    );
    // `@` after slash command argument triggers mention.
    assert_eq!(
        detect_trigger("/review @src/lib", 16),
        Some(Trigger {
            kind: TriggerKind::Mention,
            query: "src/lib".to_owned(),
            from: 8,
            to: 16,
        })
    );
    // Email address is NOT an `@` trigger.
    assert_eq!(detect_trigger("mail user@example.com", 21), None);
    // Multibyte UTF-8 before `@` after newline works cleanly.
    let text = "привет\n@tema";
    assert_eq!(
        detect_trigger(text, text.len()),
        Some(Trigger {
            kind: TriggerKind::Mention,
            query: "tema".to_owned(),
            from: "привет\n".len(),
            to: text.len(),
        })
    );
    // Space after `@foo` closes the trigger.
    assert_eq!(detect_trigger("check @foo bar", 14), None);
}

#[test]
fn fuzzy_filters_commands_and_produces_exact_byte_highlights() {
    let cmds = sample_commands();
    let all = filter_commands(&cmds, "", 8);
    assert_eq!(all.len(), 4);
    assert!(all[0].name_highlights.is_empty());

    let hits = filter_commands(&cmds, "md", 8);
    // "mode" and "model" match by name (+20); "export" matches lower via help ("markdown").
    assert_eq!(hits.len(), 3);
    assert_eq!(cmds[hits[0].index].name, "mode");
    assert_eq!(hits[0].name_highlights, vec![0..1, 2..3]);
    assert_eq!(cmds[hits[1].index].name, "model");
    assert_eq!(hits[1].name_highlights, vec![0..1, 2..3]);
    assert_eq!(cmds[hits[2].index].name, "export");
    assert!(hits[2].name_highlights.is_empty());

    // Help fallback finds "export" when querying "transcript".
    let by_help = filter_commands(&cmds, "transcript", 8);
    assert_eq!(by_help.len(), 1);
    assert_eq!(cmds[by_help[0].index].name, "export");
    assert!(by_help[0].name_highlights.is_empty());

    // App registry builds non-empty built-in commands cleanly.
    let app_cmds = ComposerCommand::from_app_commands();
    assert!(app_cmds.iter().any(|c| c.name == "model" && !c.is_skill));
}

#[test]
fn fuzzy_file_ranking_and_file_index_integration() {
    let index = Arc::new(FileIndex::from_paths(
        "/repo",
        &[
            "src/",
            "src/composer.rs",
            "src/theme.rs",
            "crates/pled-harness-gui/src/widgets/popover.rs",
            "README.md",
        ],
    ));

    let source = FileCandidates::from(Arc::clone(&index));
    let (raw_top, needs_filter) = source.query("");
    assert!(!needs_filter);
    assert!(
        raw_top
            .first()
            .is_some_and(|c| c.is_dir && c.path == "src/")
    );

    let (raw_pop, _) = source.query("pop");
    let highlighted = highlight_file_candidates(raw_pop, "pop", 8);
    assert_eq!(highlighted.len(), 1);
    assert_eq!(highlighted[0].base_name, "popover.rs");
    assert_eq!(
        highlighted[0].parent_dir,
        "crates/pled-harness-gui/src/widgets"
    );
    assert_eq!(highlighted[0].base_highlights, vec![0..3]);

    // Static list ranks basename match higher than deep path match.
    let static_list = vec![
        AtCandidate {
            path: "pop/other.rs".to_owned(),
            is_dir: false,
        },
        AtCandidate {
            path: "src/popover.rs".to_owned(),
            is_dir: false,
        },
    ];
    let ranked = rank_file_candidates(&static_list, "pop", 8);
    assert_eq!(ranked[0].candidate.path, "src/popover.rs");
    assert_eq!(ranked[0].base_highlights, vec![0..3]);

    // Split path handles root files and directories.
    assert_eq!(
        split_candidate_path("crates/a/"),
        ("crates".to_owned(), "a/".to_owned())
    );
    assert_eq!(
        split_candidate_path("Cargo.toml"),
        (String::new(), "Cargo.toml".to_owned())
    );
}

#[test]
fn command_and_mention_acceptance_and_selection_wrap() {
    let cmds = sample_commands();
    assert_eq!(
        command_accept_behavior(&cmds[0], false),
        CommandAccept::Run("/model".to_owned())
    );
    assert_eq!(
        command_accept_behavior(&cmds[0], true),
        CommandAccept::Insert("/model ".to_owned())
    );
    assert_eq!(
        command_accept_behavior(&cmds[2], false),
        CommandAccept::Insert("/export ".to_owned())
    );
    assert_eq!(
        command_accept_behavior(&cmds[3], false),
        CommandAccept::Insert("/rust-review ".to_owned())
    );

    let file = AtCandidate {
        path: "src/lib.rs".to_owned(),
        is_dir: false,
    };
    assert_eq!(
        apply_mention_completion("open @li please", 5, 8, &file),
        ("open @src/lib.rs  please".to_owned(), 17)
    );

    let dir = AtCandidate {
        path: "src/".to_owned(),
        is_dir: true,
    };
    assert_eq!(
        apply_mention_completion("@sr", 0, 3, &dir),
        ("@src/".to_owned(), 5)
    );

    assert_eq!(step_popup_selection(0, 4, -1), 3);
    assert_eq!(step_popup_selection(3, 4, 1), 0);
    assert_eq!(step_popup_selection(0, 0, 1), 0);
}

#[test]
fn attachment_chip_list_ops_cap_and_submit_composition() {
    let mut list = AttachmentList::new();
    let png = synthetic_png(320, 200);
    let img = ComposerImage {
        bytes: Arc::from(png.as_slice()),
        mime: "image/png".to_owned(),
        name: None,
        path: None,
        uploaded: None,
    };
    let id1 = list.push_image(img.clone()).expect("first image fits");
    let chip1 = list.get(id1).expect("chip present");
    assert_eq!(chip1.display_name, "Image 1");
    assert_eq!(chip1.dimensions, Some((320, 200)));
    assert_eq!(chip1.meta_label, "320×200 · png · 24 B");

    let id2 = list
        .push_file(PathBuf::from("src/main.rs"), Some(2048), false)
        .expect("file chip fits");
    assert_eq!(list.len(), 2);

    // File chips stay out of the text: the message attaches them.
    let (composed_text, composed_images, composed_files) =
        list.compose_submit_payload("  explain this ");
    assert_eq!(composed_text, "explain this");
    assert_eq!(composed_images.len(), 1);
    assert_eq!(composed_images[0].name.as_deref(), Some("Image 1"));
    assert_eq!(composed_files.len(), 1);
    assert_eq!(
        composed_files[0].path.as_deref(),
        Some(Path::new("src/main.rs"))
    );
    assert_eq!(composed_files[0].name, "main.rs");
    assert_eq!(composed_files[0].size_bytes, Some(2048));
    assert!(!composed_files[0].is_dir);
    assert!(composed_files[0].uploaded.is_none());
    assert_eq!(list.get(id2).expect("file chip").meta_label, "2 KB · file");

    // A file already on the remote host goes out as that upload, with no path.
    let uploaded = list
        .push_uploaded("b.docx".to_owned(), "ab".repeat(32), None)
        .expect("uploaded chip fits");
    let (_, _, files) = list.compose_submit_payload("");
    assert_eq!(files[1].path, None);
    assert_eq!(files[1].uploaded.as_deref(), Some("ab".repeat(32).as_str()));
    assert_eq!(list.get(uploaded).expect("chip").meta_label, "DOCX");
    assert!(list.remove_by_id(uploaded).is_some());

    // Removing by id and popping last.
    assert!(list.remove_by_id(id2).is_some());
    assert_eq!(list.len(), 1);
    assert!(list.pop_last().is_some());
    assert!(list.is_empty());

    // Cap enforcement.
    for _ in 0..(MAX_ATTACHMENTS + 5) {
        let _ = list.push_image(img.clone());
    }
    assert_eq!(list.len(), MAX_ATTACHMENTS);

    // Queued steer cap evicts oldest entries.
    let mut steers = QueuedSteerList::default();
    for i in 0..(MAX_QUEUED_STEERS + 3) {
        steers.push(format!("steer   {i}"));
    }
    assert_eq!(steers.len(), MAX_QUEUED_STEERS);
    assert_eq!(steers.items()[0], "steer 3");
}

#[test]
fn a_remote_window_sends_files_of_bounded_size_and_no_folders() {
    use super::chips::remote_rejection;
    use super::types::AttachRejection;
    use pled_harness_types::MAX_UPLOAD_BYTES;

    let mut list = AttachmentList::new();
    let small = list
        .push_file(PathBuf::from("/h/a.pdf"), Some(10), false)
        .unwrap();
    let limit = list
        .push_file(
            PathBuf::from("/h/at-limit.bin"),
            Some(MAX_UPLOAD_BYTES),
            false,
        )
        .unwrap();
    let big = list
        .push_file(
            PathBuf::from("/h/big.bin"),
            Some(MAX_UPLOAD_BYTES + 1),
            false,
        )
        .unwrap();
    let folder = list
        .push_file(PathBuf::from("/h/inbox"), None, true)
        .unwrap();
    let unreadable = list
        .push_file(PathBuf::from("/h/gone.txt"), None, false)
        .unwrap();
    let uploaded = list
        .push_uploaded("b.docx".to_owned(), "ab".repeat(32), None)
        .unwrap();
    let image = list
        .push_image(ComposerImage {
            bytes: Arc::from(&[1u8, 2, 3][..]),
            mime: "image/png".to_owned(),
            name: Some("p.png".to_owned()),
            path: None,
            uploaded: None,
        })
        .unwrap();

    // The message total is judged on its own below.
    let verdict = |id| remote_rejection(list.get(id).unwrap(), 0);
    assert_eq!(verdict(small), None);
    assert_eq!(verdict(limit), None);
    assert_eq!(
        verdict(big),
        Some(AttachRejection::TooLarge {
            name: "big.bin".to_owned()
        })
    );
    assert_eq!(
        verdict(folder),
        Some(AttachRejection::Folder {
            name: "inbox".to_owned()
        })
    );
    assert_eq!(
        verdict(unreadable),
        Some(AttachRejection::Unreadable {
            name: "gone.txt".to_owned()
        })
    );
    assert_eq!(verdict(uploaded), None);
    assert_eq!(verdict(image), None);

    for rejection in [
        AttachRejection::TooLarge {
            name: "big.bin".to_owned(),
        },
        AttachRejection::Folder {
            name: "inbox".to_owned(),
        },
        AttachRejection::Unreadable {
            name: "gone.txt".to_owned(),
        },
        AttachRejection::TotalTooLarge {
            name: "more.bin".to_owned(),
        },
    ] {
        assert!(rejection.message().contains(match &rejection {
            AttachRejection::TooLarge { name }
            | AttachRejection::TotalTooLarge { name }
            | AttachRejection::Folder { name }
            | AttachRejection::Unreadable { name } => name.as_str(),
        }));
    }
}

#[test]
fn the_files_of_one_message_to_a_remote_host_stay_within_the_message_cap() {
    use super::chips::remote_rejection;
    use super::types::AttachRejection;
    use pled_harness_types::{MAX_UPLOAD_BYTES, MAX_UPLOAD_MESSAGE_BYTES};

    let mut list = AttachmentList::new();
    // Two files of the biggest allowed size are over what one message may carry.
    let first = list
        .push_file(PathBuf::from("/h/a.bin"), Some(MAX_UPLOAD_BYTES), false)
        .unwrap();
    assert_eq!(list.upload_bytes(), MAX_UPLOAD_BYTES);
    assert_eq!(
        remote_rejection(list.get(first).unwrap(), list.upload_bytes()),
        None
    );
    let second = list
        .push_file(PathBuf::from("/h/b.bin"), Some(MAX_UPLOAD_BYTES), false)
        .unwrap();
    assert_eq!(list.upload_bytes(), 2 * MAX_UPLOAD_BYTES);
    const { assert!(2 * MAX_UPLOAD_BYTES <= MAX_UPLOAD_MESSAGE_BYTES) };
    assert_eq!(
        remote_rejection(list.get(second).unwrap(), list.upload_bytes()),
        None,
        "exactly at the cap is allowed"
    );
    let third = list
        .push_file(PathBuf::from("/h/c.bin"), Some(1), false)
        .unwrap();
    assert_eq!(
        remote_rejection(list.get(third).unwrap(), list.upload_bytes()),
        Some(AttachRejection::TotalTooLarge {
            name: "c.bin".to_owned()
        })
    );
    // Folders and images add nothing; an upload that already went counts.
    let mut other = AttachmentList::new();
    other.push_file(PathBuf::from("/h/d"), None, true).unwrap();
    other
        .push_uploaded("e.bin".to_owned(), "ab".repeat(32), Some(7))
        .unwrap();
    assert_eq!(other.upload_bytes(), 7);
}

#[test]
fn image_header_detection_dimensions_and_metadata_formatting() {
    let png = synthetic_png(1920, 1080);
    assert_eq!(detect_image_mime(&png, None), Some("image/png"));
    assert_eq!(parse_image_dimensions(&png), Some((1920, 1080)));
    assert_eq!(
        format_image_meta(Some((1920, 1080)), "image/png", 49_152),
        "1920×1080 · png · 48 KB"
    );

    let gif = b"GIF89a\x40\x01\xf0\x00";
    assert_eq!(detect_image_mime(gif, None), Some("image/gif"));
    assert_eq!(parse_image_dimensions(gif), Some((320, 240)));

    // Minimal valid JPEG SOF0 header: SOI + SOF0 (length 11, prec 8, h=128, w=256).
    let jpeg = [
        0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x00, 0x80, 0x01, 0x00, 0x01, 0x01, 0x11, 0x00,
    ];
    assert_eq!(detect_image_mime(&jpeg, None), Some("image/jpeg"));
    assert_eq!(parse_image_dimensions(&jpeg), Some((256, 128)));

    assert_eq!(
        detect_image_mime(&[], Some(Path::new("photo.webp"))),
        Some("image/webp")
    );
    assert_eq!(detect_image_mime(&[], Some(Path::new("main.rs"))), None);
    assert_eq!(parse_image_dimensions(b"not an image"), None);
    assert_eq!(format_file_meta(Some(1536), false), "2 KB · file");
    assert_eq!(format_file_meta(None, true), "folder");
}

#[test]
fn mode_tones_and_double_esc_stop_state_machine() {
    assert_eq!(mode_tone("Auto"), ModeTone::Auto);
    assert_eq!(mode_tone("plan"), ModeTone::Plan);
    assert_eq!(mode_tone("BYPASS"), ModeTone::Bypass);
    assert_eq!(mode_tone("Build"), ModeTone::Build);

    let t0 = Instant::now();
    assert_eq!(
        step_esc_stop(false, None, t0),
        (EscStopDecision::Ignored, None)
    );

    let (d1, armed) = step_esc_stop(true, None, t0);
    assert_eq!(d1, EscStopDecision::Armed);
    assert!(armed.is_some());

    let (d2, armed2) = step_esc_stop(true, armed, t0 + Duration::from_millis(400));
    assert_eq!(d2, EscStopDecision::Stop);
    assert!(armed2.is_none());

    // Expired arming re-arms rather than stopping immediately.
    let (d3, armed3) = step_esc_stop(
        true,
        armed,
        t0 + ESC_DOUBLE_PRESS_WINDOW + Duration::from_millis(50),
    );
    assert_eq!(d3, EscStopDecision::Armed);
    assert!(armed3.is_some());

    // Fuzzy highlight returns coalesced ranges and None on miss.
    let (_, hl) = fuzzy_match_highlights("ab", "xxabxx").expect("match");
    assert_eq!(hl, vec![2..4]);
    assert!(fuzzy_match_highlights("xyz", "abc").is_none());

    // Contract enum shape smoke check.
    let ev = ComposerEvent::Submit {
        text: "hi".to_owned(),
        images: Vec::new(),
        files: Vec::new(),
        steer: false,
    };
    assert!(matches!(ev, ComposerEvent::Submit { steer: false, .. }));
}

#[test]
fn composer_public_contract_signatures_typecheck() {
    fn _assert_contract(
        composer: &mut super::Composer,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<super::Composer>,
    ) {
        let _: fn(&mut gpui::Window, &mut gpui::Context<super::Composer>) -> super::Composer =
            super::Composer::new;
        let _: fn(&mut super::Composer, Vec<ComposerCommand>, &mut gpui::Context<super::Composer>) =
            super::Composer::set_commands;
        let _: fn(&mut super::Composer, bool, &mut gpui::Context<super::Composer>) =
            super::Composer::set_busy;
        let _: fn(&super::Composer, &mut gpui::Window, &mut gpui::App) = super::Composer::focus;
        let _: fn(&mut super::Composer, &str, &mut gpui::Context<super::Composer>) =
            super::Composer::insert_text;
        let _: fn(&super::Composer) -> &str = super::Composer::text;
        let _: fn(&mut super::Composer, &mut gpui::Context<super::Composer>) =
            super::Composer::clear;

        composer.set_file_candidates(Vec::<AtCandidate>::new(), cx);
        composer.set_file_candidates(Arc::new(FileIndex::default()), cx);
        composer.set_file_candidate_provider(|_| Vec::new(), cx);
        composer.set_model_label(gpui::SharedString::from("Opus 5.5"), cx);
        composer.set_effort_label(gpui::SharedString::from("High"), cx);
        composer.set_mode_label(gpui::SharedString::from("Build"), cx);
        let _ = (window, composer.text());

        fn _assert_emitter<T: gpui::EventEmitter<ComposerEvent>>() {}
        _assert_emitter::<super::Composer>();

        let _ = ComposerEvent::Submit {
            text: String::new(),
            images: vec![ComposerImage {
                bytes: Arc::from(&[][..]),
                mime: String::new(),
                name: None,
                path: None,
                uploaded: None,
            }],
            files: Vec::new(),
            steer: false,
        };
        let _ = ComposerEvent::Stop;
        let _ = ComposerEvent::ModeCycle;
        let _ = ComposerEvent::OpenModelPicker;
        let _ = ComposerEvent::OpenEffortMenu;
    }

    let _ = _assert_contract;
}

#[test]
fn trigger_menu_state_dismisses_on_esc_caret_exit_and_reopens_only_on_new_trigger() {
    let mut state = TriggerMenuState::default();

    // Typing Cyrillic `@ОТЧ` opens the Mention popup.
    let text1 = "@ОТЧ";
    let (changed, key_changed) = state.on_text_edit(text1, text1.len());
    assert!(changed && key_changed);
    assert!(state.is_open());
    assert_eq!(state.active().map(|t| t.kind), Some(TriggerKind::Mention));
    assert_eq!(state.active().map(|t| t.query.as_str()), Some("ОТЧ"));

    // Pressing Esc (or clicking outside) closes the popup without clearing text.
    assert!(state.dismiss());
    assert!(!state.is_open());
    assert!(!state.dismiss()); // second dismiss is a no-op

    // Continuing to type inside the same dismissed `@ОТЧЕТ` token keeps it closed.
    let text2 = "@ОТЧЕТ";
    let (changed, _) = state.on_text_edit(text2, text2.len());
    assert!(!changed);
    assert!(!state.is_open());

    // Moving the caret away and back onto `@ОТЧЕТ` without typing a new trigger stays closed.
    let _ = state.on_caret_move(text2, 0);
    assert!(!state.is_open());
    let _ = state.on_caret_move(text2, text2.len());
    assert!(!state.is_open());

    // Typing space + a new `@` trigger reopens the popup at the new offset.
    let text3 = "@ОТЧЕТ @sr";
    let _ = state.on_text_edit("@ОТЧЕТ ", "@ОТЧЕТ ".len());
    assert!(!state.is_open());
    let (changed, key_changed) = state.on_text_edit(text3, text3.len());
    assert!(changed && key_changed);
    assert!(state.is_open());
    assert_eq!(state.active().map(|t| t.query.as_str()), Some("sr"));

    // Caret moving within the same open token keeps it open and narrows query.
    let (changed, key_changed) = state.on_caret_move(text3, text3.len() - 1);
    assert!(changed && !key_changed);
    assert!(state.is_open());
    assert_eq!(state.active().map(|t| t.query.as_str()), Some("s"));

    // Caret leaving the open trigger token closes the popup.
    let (changed, _) = state.on_caret_move(text3, 2);
    assert!(changed);
    assert!(!state.is_open());

    // Moving caret back into `@sr` without editing does NOT reopen it.
    let (changed, _) = state.on_caret_move(text3, text3.len());
    assert!(!changed);
    assert!(!state.is_open());

    // Slash command popup: open `/mo`, Esc dismisses, deleting `/` clears dismissal, retyping `/` reopens.
    state.reset();
    let _ = state.on_text_edit("/mo", 3);
    assert_eq!(state.active().map(|t| t.kind), Some(TriggerKind::Slash));
    assert!(state.dismiss());
    assert!(!state.is_open());
    let _ = state.on_text_edit("/mod", 4);
    assert!(!state.is_open());
    // Delete the token completely.
    let _ = state.on_text_edit("", 0);
    assert!(!state.is_open());
    assert!(state.dismissed_key().is_none());
    // Typing a fresh `/` reopens.
    let (changed, key_changed) = state.on_text_edit("/", 1);
    assert!(changed && key_changed);
    assert!(state.is_open());
    assert_eq!(state.active().map(|t| t.kind), Some(TriggerKind::Slash));
}

#[test]
fn effort_anchor_tracks_footer_button_right_edge_instead_of_viewport_center() {
    use super::menus::compute_effort_anchor_from_footer;
    use gpui::{Bounds, point, px, size};

    let footer = Bounds::new(point(px(200.0), px(700.0)), size(px(780.0), px(38.0)));
    let frame = Bounds::new(point(px(0.0), px(0.0)), size(px(1400.0), px(900.0)));
    let anchor = compute_effort_anchor_from_footer(Some(footer), frame, "High".len());

    // Footer right is 980; send button (28) + right padding (6) + gap (6) = 40 -> anchor right = 940.
    assert_eq!(anchor.right(), px(940.0));
    assert_eq!(anchor.top(), px(705.0));
    assert_eq!(anchor.size.height, px(26.0));
}

fn project_index() -> Arc<FileIndex> {
    Arc::new(FileIndex::from_paths(
        "/work/proj",
        &[
            "Cargo.toml",
            "README.md",
            "src/",
            "src/main.rs",
            "src/lib.rs",
            "tests/",
            "tests/it.rs",
            "docs/",
            "docs/guide.md",
            ".gitignore",
        ],
    ))
}

#[test]
fn bare_at_opens_at_once_and_lists_the_first_five_top_level_entries() {
    let mut menu = TriggerMenuState::default();
    menu.on_text_edit("@", 1);
    let trigger = menu.active().expect("a bare @ opens the popup").clone();
    assert_eq!(trigger.kind, TriggerKind::Mention);
    assert_eq!(trigger.query, "");

    let source = FileCandidates::from(project_index());
    let (raw, needs_filter) = source.query(&trigger.query);
    assert!(!needs_filter);
    let limit = mention_popup_limit(&trigger.query);
    assert_eq!(limit, 5);
    let ranked = highlight_file_candidates(raw, &trigger.query, limit);
    let paths: Vec<&str> = ranked.iter().map(|r| r.candidate.path.as_str()).collect();
    // The cwd's own entries (nothing from inside a directory), folders first.
    assert_eq!(
        paths,
        ["docs/", "src/", "tests/", ".gitignore", "Cargo.toml"]
    );
}

#[test]
fn typing_narrows_with_the_full_popup_cap_and_folders_drill_down() {
    assert_eq!(mention_popup_limit("sr"), MAX_POPUP_ITEMS);

    let index = project_index();
    let source = FileCandidates::from(index);
    let (hits, _) = source.query("main");
    assert_eq!(hits.first().map(|c| c.path.as_str()), Some("src/main.rs"));

    // Accepting a folder keeps the cursor on it so the popup lists its contents.
    let dir = AtCandidate {
        path: "src/".to_owned(),
        is_dir: true,
    };
    let (text, caret) = apply_mention_completion("@", 0, 1, &dir);
    assert_eq!((text.as_str(), caret), ("@src/", 5));
    let trigger = detect_trigger(&text, caret).expect("still a mention");
    assert_eq!(trigger.query, "src/");
    let (inside, _) = source.query(&trigger.query);
    let inside: Vec<&str> = inside.iter().map(|c| c.path.as_str()).collect();
    assert!(inside.contains(&"src/main.rs") && inside.contains(&"src/lib.rs"));
    assert!(
        !inside.contains(&"src/"),
        "the folder is no completion of itself"
    );
}

#[test]
fn until_the_index_lands_the_popup_says_indexing_not_no_match() {
    let source = FileCandidates::from(None::<Arc<FileIndex>>);
    assert!(source.is_indexing());
    assert_eq!(source.query("").0.len(), 0);

    let snapshot = build_mention_snapshot(&[], &HashSet::new(), 0, source.is_indexing());
    assert!(matches!(
        snapshot,
        ActiveMenuSnapshot::Mention { indexing: true, ref rows, .. } if rows.is_empty()
    ));
    assert!(!FileCandidates::from(project_index()).is_indexing());
}

#[test]
fn a_leading_bang_switches_to_shell_mode_and_deleting_it_switches_back() {
    assert_eq!(input_mode(""), InputMode::Prompt);
    assert_eq!(input_mode("ls -la"), InputMode::Prompt);
    assert_eq!(input_mode("!"), InputMode::Shell);
    assert_eq!(input_mode("!git status"), InputMode::Shell);
    // `!` anywhere but the start is just text.
    assert_eq!(input_mode("what does ! mean"), InputMode::Prompt);
    // Backspace on the lone `!` leaves shell mode.
    let mut draft = String::from("!");
    draft.pop();
    assert_eq!(input_mode(&draft), InputMode::Prompt);
}

#[test]
fn a_bare_bang_has_nothing_to_run_and_is_not_sent_to_the_model() {
    assert!(!can_submit("!", false));
    assert!(!can_submit("!   ", false));
    assert!(can_submit("!ls", false));
    assert!(can_submit("hello", false));
    assert!(!can_submit("   ", false));
    // An image-only prompt is a message.
    assert!(can_submit("", true));
    assert!(can_submit("!", true));
}

#[test]
fn only_bypass_keeps_a_hint_of_warning_colour() {
    for label in ["Build", "Auto", "Plan", "unknown"] {
        assert_eq!(
            mode_warning_tint(mode_tone(label)),
            None,
            "{label} reads neutral"
        );
    }
    let tint = mode_warning_tint(mode_tone("Bypass")).expect("bypass is flagged");
    assert!(
        (0.0..=0.5).contains(&tint),
        "restrained, not saturated: {tint}"
    );
}

#[test]
fn the_fusion_tooltip_names_both_routes_and_their_jobs() {
    use pled_harness_types::{FusionPick, ModelRoute};
    let tip = super::fusion_tooltip(&FusionPick {
        lead: ModelRoute::new("devin", "gpt"),
        sidekick: ModelRoute::new("devin", "swe"),
    });
    assert_eq!(tip.len(), 2);
    assert!(tip[0].starts_with("Lead: devin/gpt") && tip[0].contains("reviews"));
    assert!(tip[1].starts_with("Sidekick: devin/swe") && tip[1].contains("implements"));
}

#[gpui::test]
fn narrow_composer_footer_keeps_action_button_inside_card(cx: &mut gpui::TestAppContext) {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui::{
        AppContext as _, Bounds, Context, IntoElement, ParentElement, Pixels, Render, SharedString,
        Styled, TestAppContext, Window, div, px,
    };

    use super::Composer;
    use super::action_state::FooterAction;
    use super::footer::{FooterState, render_footer_div};
    use super::model_chip::ModelBadge;
    use crate::theme::{ActiveTheme as _, Theme, ThemeMode};
    use crate::voice::VoiceUiState;

    struct NarrowFooterHost {
        composer: gpui::Entity<Composer>,
        action: FooterAction,
        children_bounds: Rc<RefCell<Vec<Bounds<Pixels>>>>,
        card_width: Pixels,
    }

    impl Render for NarrowFooterHost {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let theme = cx.theme().clone();
            let bounds_ref = self.children_bounds.clone();
            let action = self.action;
            let footer_el = self.composer.update(cx, |_, cx| {
                let mode = SharedString::new_static("Bypass");
                let model = SharedString::new_static("Claude Sonnet 5.6");
                let effort = SharedString::new_static("High");
                let mut badge = ModelBadge::default();
                badge.icon = Some("claude");
                render_footer_div(
                    FooterState {
                        mode_label: &mode,
                        model_label: &model,
                        model_badge: &badge,
                        effort_label: &effort,
                        action,
                        shell_mode: false,
                        voice_state: &VoiceUiState::Idle,
                        voice_live_enabled: true,
                        beginner_mode: false,
                    },
                    &theme,
                    cx,
                )
                .on_children_prepainted(move |children, _, _| {
                    *bounds_ref.borrow_mut() = children.to_vec();
                })
                .into_any_element()
            });

            // CENTER_MIN_W_PX (360) minus composer outer px(24) on each side = 312px card width.
            div().w(self.card_width).child(footer_el)
        }
    }

    let check = |cx: &mut TestAppContext, action: FooterAction, card_width: f32| {
        cx.update(|cx| Theme::init(ThemeMode::Dark, cx));
        let measured = Rc::new(RefCell::new(Vec::new()));
        let measured_for_view = measured.clone();
        let window = cx.add_window(move |window, cx| {
            let composer = cx.new(|cx| Composer::new(window, cx));
            NarrowFooterHost {
                composer,
                action,
                children_bounds: measured_for_view,
                card_width: px(card_width),
            }
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
        })
        .expect("draw narrow footer");
        let children = measured.borrow();
        assert!(
            children.len() >= 5,
            "expected all footer controls, got {}",
            children.len()
        );
        let action_bounds = children.last().copied().expect("action button bounds");
        let mode_bounds = children.first().copied().expect("mode chip bounds");
        assert!(
            mode_bounds.left() >= px(-0.5),
            "mode chip left escaped card: {:?}",
            mode_bounds
        );
        assert!(
            action_bounds.right() <= px(card_width + 0.5),
            "action button overflowed {card_width}px card (action={:?})",
            action_bounds
        );
        assert!(
            action_bounds.size.width >= px(27.5),
            "action button was crushed: {:?}",
            action_bounds
        );
    };

    check(cx, FooterAction::Send { enabled: false }, 312.0);
    check(cx, FooterAction::Queue, 312.0);
}

#[gpui::test]
fn restore_draft_payload_rebuilds_attachments_and_merges_text(cx: &mut gpui::TestAppContext) {
    use crate::composer::Composer;
    use crate::theme::{Theme, ThemeMode};

    cx.update(|cx| Theme::init(ThemeMode::Dark, cx));
    let png = synthetic_png(40, 20);
    let window = cx.add_window(move |window, cx| {
        let mut composer = Composer::new(window, cx);
        composer.set_text("new typing", cx);
        composer.restore_draft_payload(
            "failed prompt",
            vec![ComposerImage {
                bytes: Arc::from(png.as_slice()),
                mime: "image/png".to_owned(),
                name: Some("shot.png".to_owned()),
                path: None,
                uploaded: None,
            }],
            vec![super::types::ComposerFile {
                path: None,
                name: "paste-1.txt".to_owned(),
                size_bytes: Some(5),
                is_dir: false,
                uploaded: None,
                inline_bytes: Some(Arc::from(&b"hello"[..])),
            }],
            cx,
        );
        composer
    });
    window
        .update(cx, |composer, _window, _cx| {
            assert!(composer.text().contains("failed prompt"));
            assert!(composer.text().contains("new typing"));
            assert_eq!(composer.attachments.len(), 2);
            assert_eq!(composer.image_preview_count(), 1);
        })
        .unwrap();
}
