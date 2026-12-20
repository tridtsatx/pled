use std::cell::RefCell;
use std::rc::Rc;

use gpui::{AppContext as _, TestAppContext};
use pled_harness_types::{Config, FileKind, FileRef};

use crate::app::theme_mode_for_config;
use crate::files::attach_chip::ChipClick;
use crate::theme::Theme;
use crate::transcript::{TranscriptView, TranscriptViewEvent};

#[gpui::test]
fn uploads_dir_isolation_reveals_custom_uploads_and_opens_local_files(cx: &mut TestAppContext) {
    cx.update(|cx| Theme::init(theme_mode_for_config(&Config::default()), cx));
    let ide_home = tempfile::tempdir().expect("ide home");
    let project = tempfile::tempdir().expect("project");

    let custom_uploads = ide_home.path().join("uploads");
    let stored = custom_uploads.join("ab".repeat(32));
    std::fs::create_dir_all(&stored).expect("uploads dir");
    let uploaded = stored.join("invoice.pdf");
    std::fs::write(&uploaded, b"%PDF").expect("uploaded");

    let local_file = project.path().join("notes.pdf");
    std::fs::write(&local_file, b"%PDF").expect("local");

    let view = cx.add_window(|_, cx| TranscriptView::new(cx));
    view.update(cx, |view, _, _| {
        // Before an uploads_dir is configured, chips fail closed (Reveal, never Open).
        assert_eq!(view.user_file_click(&uploaded), ChipClick::Reveal);
        assert_eq!(view.user_file_click(&local_file), ChipClick::Reveal);

        // Once configured with the embedded panel's uploads_dir, uploads inside it are
        // revealed while local files outside it open.
        view.set_uploads_dir(custom_uploads.clone());
        assert_eq!(view.user_file_click(&uploaded), ChipClick::Reveal);
        assert_eq!(view.user_file_click(&local_file), ChipClick::Open);
    })
    .expect("view");
}

#[gpui::test]
fn clicking_a_local_file_chip_emits_open_file_event(cx: &mut TestAppContext) {
    cx.update(|cx| Theme::init(theme_mode_for_config(&Config::default()), cx));
    let ide_home = tempfile::tempdir().expect("ide home");
    let project = tempfile::tempdir().expect("project");
    let custom_uploads = ide_home.path().join("uploads");
    std::fs::create_dir_all(&custom_uploads).expect("uploads dir");

    let local_file = project.path().join("notes.pdf");
    std::fs::write(&local_file, b"%PDF").expect("local");
    let files = vec![FileRef {
        path: local_file.to_string_lossy().into_owned(),
        name: "notes.pdf".to_owned(),
        size: 4,
        kind: FileKind::Pdf,
    }];

    let events = Rc::new(RefCell::new(Vec::new()));
    let captured = events.clone();
    let window = cx.add_empty_window();
    let (_view, _sub) = window.update(|window, cx| {
        let view = cx.new(|cx| {
            let mut view = TranscriptView::new(cx);
            view.set_uploads_dir(custom_uploads.clone());
            view
        });
        let sub = cx.subscribe(&view, move |_, event: &TranscriptViewEvent, _| {
            captured.borrow_mut().push(event.clone());
        });

        let on_open = view
            .update(cx, |view, cx| view.user_file_on_open(&files, cx))
            .expect("local files offer click handler");
        on_open(0, window, cx);

        view.update(cx, |view, cx| {
            view.remote = true;
            assert!(view.user_file_on_open(&files, cx).is_none());
        });

        (view, sub)
    });

    assert_eq!(
        *events.borrow(),
        vec![TranscriptViewEvent::OpenFile(local_file)]
    );
}
