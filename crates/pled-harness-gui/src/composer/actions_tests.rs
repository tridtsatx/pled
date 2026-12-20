use std::cell::RefCell;
use std::rc::Rc;

use gpui::{AppContext as _, TestAppContext};
use pled_harness_types::Config;

use super::super::Composer;
use super::super::chips::MAX_ATTACHMENTS;
use super::super::types::{AttachRejection, ComposerEvent};
use crate::app::theme_mode_for_config;
use crate::theme::Theme;

#[gpui::test]
fn attach_path_chip_distinguishes_added_full_and_rejected(cx: &mut TestAppContext) {
    cx.update(|cx| Theme::init(theme_mode_for_config(&Config::default()), cx));
    let dir = tempfile::tempdir().expect("scratch dir");
    let inbox = dir.path().join("inbox");
    std::fs::create_dir(&inbox).expect("inbox");
    let note = dir.path().join("note.txt");
    std::fs::write(&note, "hello").expect("note");
    let missing = dir.path().join("missing.txt");

    let rejected = Rc::new(RefCell::new(Vec::new()));
    let captured = rejected.clone();
    let window = cx.add_empty_window();
    let (_composer, _sub) = window.update(|window, cx| {
        let composer = cx.new(|cx| Composer::new(window, cx));
        let sub = cx.subscribe(&composer, move |_, event: &ComposerEvent, _| {
            if let ComposerEvent::AttachRejected(rejection) = event {
                captured.borrow_mut().push(rejection.clone());
            }
        });

        composer.update(cx, |composer, cx| {
            // Remote window: folder is rejected and emits AttachRejected.
            composer.set_local_files(false);
            assert_eq!(
                composer.attach_path_chip(&inbox, cx),
                Err(AttachRejection::Folder {
                    name: "inbox".to_owned(),
                })
            );
            assert!(composer.attachments.is_empty());

            // Local window: nonexistent path is rejected and emits AttachRejected.
            composer.set_local_files(true);
            assert_eq!(
                composer.attach_path_chip(&missing, cx),
                Err(AttachRejection::Unreadable {
                    name: "missing.txt".to_owned(),
                })
            );
            assert!(composer.attachments.is_empty());

            // Fill up to MAX_ATTACHMENTS -> Ok(true); one more -> Ok(false) (Full, no rejection).
            for _ in 0..MAX_ATTACHMENTS {
                assert_eq!(composer.attach_path_chip(&note, cx), Ok(true));
            }
            assert_eq!(composer.attachments.len(), MAX_ATTACHMENTS);
            assert_eq!(composer.attach_path_chip(&note, cx), Ok(false));
        });

        (composer, sub)
    });

    assert_eq!(
        *rejected.borrow(),
        vec![
            AttachRejection::Folder {
                name: "inbox".to_owned(),
            },
            AttachRejection::Unreadable {
                name: "missing.txt".to_owned(),
            },
        ]
    );
}
