use std::cell::RefCell;
use std::path::PathBuf;

use gpui::TestAppContext;
use pled_harness_config::Paths;
use pled_harness_config::registry::SettingsTab;
use pled_harness_types::Config;

use super::*;
use crate::embed::{FileTarget, SettingsRequest};
use crate::shell::OpenPalette;

/// What the host was asked, in order.
#[derive(Default)]
struct Recorder {
    files: RefCell<Vec<FileTarget>>,
    settings: RefCell<Vec<SettingsTab>>,
}

impl EmbedHost for Rc<Recorder> {
    fn open_file(&self, target: FileTarget, _window: &mut Window, _cx: &mut App) {
        self.files.borrow_mut().push(target);
    }

    fn open_settings(&self, request: SettingsRequest, _window: &mut Window, _cx: &mut App) {
        self.settings.borrow_mut().push(request.tab);
    }
}

/// The daemon bridge runs on this; the scratch dir keeps everything off the user's Pled Harness dirs.
struct Scratch {
    runtime: tokio::runtime::Runtime,
    dir: tempfile::TempDir,
}

impl Scratch {
    fn new() -> Self {
        Self {
            runtime: tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .enable_all()
                .build()
                .expect("runtime"),
            dir: tempfile::tempdir().expect("scratch dir"),
        }
    }

    fn options(&self) -> EmbedOptions {
        let project = self.dir.path().join("project");
        std::fs::create_dir_all(&project).expect("project dir");
        // `ConnectOnly` (the default): no daemon is started, the connection just fails.
        let mut options = EmbedOptions::new(
            Paths::under(self.dir.path()),
            self.runtime.handle().clone(),
            project,
        );
        // Given, so the shell is there as soon as the panel is.
        options.config = Some(Config::default());
        options
    }

    /// Options that leave the configuration to be read off the UI thread.
    fn loading_options(&self) -> EmbedOptions {
        let mut options = self.options();
        options.config = None;
        options
    }
}

fn bindings_of_open_palette(cx: &mut TestAppContext) -> usize {
    cx.update(|cx| {
        cx.key_bindings()
            .borrow()
            .bindings_for_action(&OpenPalette)
            .count()
    })
}

#[gpui::test]
fn two_panels_share_one_set_of_bindings(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let host: Rc<dyn EmbedHost> = Rc::new(Rc::new(Recorder::default()));

    let _first =
        cx.add_window(|window, cx| HarnessPanel::new(scratch.options(), host.clone(), window, cx));
    let after_one = bindings_of_open_palette(cx);
    assert_eq!(after_one, 1, "the palette key is bound");
    let bound = cx.update(|cx| cx.key_bindings().borrow().bindings().len());

    let _second =
        cx.add_window(|window, cx| HarnessPanel::new(scratch.options(), host.clone(), window, cx));
    assert_eq!(
        bindings_of_open_palette(cx),
        1,
        "a second panel binds nothing again"
    );
    assert_eq!(
        cx.update(|cx| cx.key_bindings().borrow().bindings().len()),
        bound
    );
    // Ctrl+Q is the standalone app's: an embedded panel leaves quitting to the host.
    let quit = cx.update(|cx| {
        cx.key_bindings()
            .borrow()
            .bindings_for_action(&crate::shell::Quit)
            .count()
    });
    assert_eq!(quit, 0);
    assert_eq!(
        cx.update(|cx| crate::shell::active_profile(cx)),
        crate::shell::KeymapProfile::Embedded
    );
}

#[gpui::test]
fn the_host_decides_files_and_settings(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let recorder = Rc::new(Recorder::default());
    let host: Rc<dyn EmbedHost> = Rc::new(recorder.clone());
    let window = cx.add_window(|window, cx| HarnessPanel::new(scratch.options(), host, window, cx));

    window
        .update(cx, |panel, window, cx| {
            panel.shell().expect("ready").update(cx, |shell, cx| {
                shell.open_link("file:///work/a.rs#L9", window, cx);
                shell.open_settings(SettingsTab::Providers, window, cx);
            });
        })
        .expect("window is open");

    assert_eq!(
        *recorder.files.borrow(),
        vec![FileTarget {
            path: PathBuf::from("/work/a.rs"),
            line: Some(9)
        }]
    );
    assert_eq!(*recorder.settings.borrow(), vec![SettingsTab::Providers]);
}

#[gpui::test]
fn files_open_in_the_host_with_native_windows_paths_and_lines(cx: &mut TestAppContext) {
    use crate::files::links::file_url;

    let scratch = Scratch::new();
    let recorder = Rc::new(Recorder::default());
    let host: Rc<dyn EmbedHost> = Rc::new(recorder.clone());
    let window = cx.add_window(|window, cx| HarnessPanel::new(scratch.options(), host, window, cx));
    for (path, suffix, line) in [
        (r"C:\dir", "", None),
        (r"C:\Мой проект\lib.rs", ":14:7", Some(14)),
        (r"\\сервер\share\Мой файл.rs", "#L23", Some(23)),
    ] {
        for link in [
            format!("{}{suffix}", file_url(path)),
            format!("pled://file/{path}{suffix}"),
        ] {
            window
                .update(cx, |panel, window, cx| {
                    panel
                        .shell()
                        .expect("ready")
                        .update(cx, |shell, cx| shell.open_link(&link, window, cx));
                })
                .expect("open");
            assert_eq!(
                recorder.files.borrow_mut().pop(),
                Some(FileTarget {
                    path: path.into(),
                    line
                })
            );
        }
    }
}

#[gpui::test]
fn remote_files_bypass_the_embedded_editor_even_when_present_locally(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let recorder = Rc::new(Recorder::default());
    let host: Rc<dyn EmbedHost> = Rc::new(recorder.clone());
    let mut options = scratch.options().into_gui_options(Config::default());
    options.remote =
        Some(crate::remote::RemoteHost::new(&options.client.paths, "test").expect("host"));
    let local = options.cwd.join("same.txt");
    std::fs::write(&local, "local only").expect("file");
    let image = options.cwd.join("same.png");
    image::RgbaImage::new(1, 1).save(&image).expect("image");
    let window = cx.add_window(|window, cx| {
        HarnessPanel::build(
            options,
            scratch.runtime.handle().clone(),
            Hosting::Embedded(host),
            None,
            window,
            cx,
        )
    });
    window
        .update(cx, |panel, window, cx| {
            panel.shell().expect("ready").update(cx, |shell, cx| {
                shell.open_link("pled://file/same.txt", window, cx);
                let viewer = shell
                    .app()
                    .read(cx)
                    .file_viewer
                    .as_ref()
                    .expect("daemon viewer");
                assert_eq!(viewer.asked, "same.txt");
                assert!(viewer.page().is_none());
                shell.open_link("pled://file/same.png", window, cx);
                // No connection: the image cannot fall back to the local file or a text page.
                assert_ne!(
                    shell
                        .app()
                        .read(cx)
                        .file_viewer
                        .as_ref()
                        .map(|v| v.asked.as_str()),
                    Some("same.png")
                );
            });
        })
        .expect("open");
    assert!(recorder.files.borrow().is_empty());
}

#[gpui::test]
fn a_selection_lands_in_the_draft_as_a_fenced_block(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let host: Rc<dyn EmbedHost> = Rc::new(Rc::new(Recorder::default()));
    let window = cx.add_window(|window, cx| HarnessPanel::new(scratch.options(), host, window, cx));

    let draft = window
        .update(cx, |panel, window, cx| {
            panel.add_attachment(
                Attachment::Selection {
                    path: Some(scratch.dir.path().join("project/src/lib.rs")),
                    lines: Some(3..=4),
                    text: "let x = 1;".to_owned(),
                },
                window,
                cx,
            );
            panel.shell().expect("ready").read(cx).composer_text(cx)
        })
        .expect("window is open");

    assert!(
        draft.starts_with("src/lib.rs:3-4\n```rs\nlet x = 1;\n```"),
        "{draft}"
    );
}

#[gpui::test]
fn an_embedded_panel_measures_itself_when_drawn(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let host: Rc<dyn EmbedHost> = Rc::new(Rc::new(Recorder::default()));
    let window = cx.add_window(|window, cx| HarnessPanel::new(scratch.options(), host, window, cx));
    let id = window
        .update(cx, |_, window, _| window.window_handle().window_id())
        .expect("window is open");
    // Opening the window draws its first frame: only the measuring element is in it, and the
    // bounds it measures are the panel's (here the whole window).
    assert!(cx.update(|cx| frame::is_measured(id, cx)));
    let (viewport, measured) = window
        .update(cx, |_, window, cx| {
            (window.viewport_size(), frame::size(window, cx))
        })
        .expect("window is open");
    assert_eq!(measured, viewport);

    // Measuring asks for another frame (the one that draws the shell); once the bounds are
    // settled a redraw asks for nothing more of its own.
    let after_first_draw = window
        .update(cx, |_, window, cx| window.simulate_next_frame(cx))
        .expect("window is open");
    cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
        .expect("window is open");
    let after_settled_draw = window
        .update(cx, |_, window, cx| window.simulate_next_frame(cx))
        .expect("window is open");
    assert!(
        after_first_draw > after_settled_draw,
        "the first draw must schedule a redraw: {after_first_draw} frame callbacks, then {after_settled_draw}"
    );

    // Closing the window drops the panel and its record.
    window
        .update(cx, |_, window, _| window.remove_window())
        .expect("window is open");
    cx.run_until_parked();
    assert!(!cx.update(|cx| frame::is_measured(id, cx)));
}

/// Runs the foreground until the runtime's blocking read has landed (bounded: a hang fails).
fn wait_until_ready(window: gpui::WindowHandle<HarnessPanel>, cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    for _ in 0..500 {
        cx.run_until_parked();
        if window
            .read_with(cx, |panel, _| panel.shell().is_some())
            .expect("window is open")
        {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the panel never finished loading");
}

#[gpui::test]
fn the_configuration_is_read_off_the_ui_thread(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let paths = Paths::under(scratch.dir.path());
    std::fs::create_dir_all(paths.config_file().parent().expect("config dir")).expect("dir");
    std::fs::write(paths.config_file(), "[ui]\nauto_copy = false\n").expect("config");
    let host: Rc<dyn EmbedHost> = Rc::new(Rc::new(Recorder::default()));
    let window =
        cx.add_window(|window, cx| HarnessPanel::new(scratch.loading_options(), host, window, cx));

    // Constructed, not ready: no shell, and the theme/auto-copy globals are not set from it yet.
    assert!(
        window
            .read_with(cx, |panel, _| panel.shell().is_none())
            .expect("window is open")
    );

    // What the host asks meanwhile is kept, in order, and runs once the shell exists.
    window
        .update(cx, |panel, window, cx| {
            panel.add_attachment(
                Attachment::Selection {
                    path: None,
                    lines: None,
                    text: "early".to_owned(),
                },
                window,
                cx,
            );
        })
        .expect("window is open");
    wait_until_ready(window, cx);

    let draft = window
        .read_with(cx, |panel, cx| {
            panel.shell().expect("ready").read(cx).composer_text(cx)
        })
        .expect("window is open");
    assert!(draft.contains("early"), "{draft}");
    assert!(
        !cx.update(|cx| crate::auto_copy::enabled(cx)),
        "the config read from disk is the one in force"
    );
}

#[gpui::test]
fn calls_beyond_the_cap_are_dropped_while_loading(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let host: Rc<dyn EmbedHost> = Rc::new(Rc::new(Recorder::default()));
    let window =
        cx.add_window(|window, cx| HarnessPanel::new(scratch.loading_options(), host, window, cx));
    window
        .update(cx, |panel, window, cx| {
            for _ in 0..(super::MAX_DEFERRED_CALLS + 8) {
                panel.new_session(window, cx);
            }
            match &panel.state {
                State::Loading { deferred, .. } => {
                    assert_eq!(deferred.len(), super::MAX_DEFERRED_CALLS);
                }
                State::Ready(_) => panic!("cannot be ready before the read lands"),
            }
        })
        .expect("window is open");
    wait_until_ready(window, cx);
}

#[gpui::test]
fn dropping_a_loading_panel_cancels_the_finish(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let host: Rc<dyn EmbedHost> = Rc::new(Rc::new(Recorder::default()));
    let window =
        cx.add_window(|window, cx| HarnessPanel::new(scratch.loading_options(), host, window, cx));
    window
        .update(cx, |_, window, _| window.remove_window())
        .expect("window is open");
    cx.executor().allow_parking();
    cx.run_until_parked();
}

#[gpui::test]
fn new_session_and_project_root_follow_the_panels_project(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let host: Rc<dyn EmbedHost> = Rc::new(Rc::new(Recorder::default()));
    let window = cx.add_window(|window, cx| HarnessPanel::new(scratch.options(), host, window, cx));
    let other = scratch.dir.path().join("other");
    std::fs::create_dir_all(&other).expect("other project");

    let (root, cwd) = window
        .update(cx, |panel, window, cx| {
            panel.set_project_root(other.clone(), window, cx);
            let app = panel.shell().expect("ready").read(cx).app().read(cx);
            (app.project_root().to_path_buf(), app.core.cwd())
        })
        .expect("window is open");
    assert_eq!(root, other);
    assert_eq!(cwd, other, "a new session would start in the new root");

    // "+" starts in the project root, wherever the attached session happens to be.
    let back = scratch.dir.path().join("project");
    let cwd = window
        .update(cx, |panel, window, cx| {
            panel.set_project_root(back.clone(), window, cx);
            panel.new_session(window, cx);
            panel
                .shell()
                .expect("ready")
                .read(cx)
                .app()
                .read(cx)
                .core
                .cwd()
        })
        .expect("window is open");
    assert_eq!(cwd, back);
}

#[gpui::test]
fn submitting_without_a_daemon_says_so_and_leaves_the_draft(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let host: Rc<dyn EmbedHost> = Rc::new(Rc::new(Recorder::default()));
    let window = cx.add_window(|window, cx| HarnessPanel::new(scratch.options(), host, window, cx));

    let (draft, toasts) = window
        .update(cx, |panel, window, cx| {
            panel.submit_attachment(
                Attachment::Selection {
                    path: None,
                    lines: None,
                    text: "diff".to_owned(),
                },
                "review this",
                window,
                cx,
            );
            let shell = panel.shell().expect("ready").read(cx);
            let toasts: Vec<String> = shell
                .app()
                .read(cx)
                .core
                .toasts
                .iter()
                .map(|toast| toast.title.clone())
                .collect();
            (shell.composer_text(cx), toasts)
        })
        .expect("window is open");
    assert_eq!(draft, "");
    assert!(toasts.iter().any(|title| title == "not sent"), "{toasts:?}");
}

#[gpui::test]
fn transcript_file_chips_and_tool_open_route_through_host_and_respect_uploads_dir(
    cx: &mut TestAppContext,
) {
    let scratch = Scratch::new();
    let recorder = Rc::new(Recorder::default());
    let host: Rc<dyn EmbedHost> = Rc::new(recorder.clone());
    let window = cx.add_window(|window, cx| HarnessPanel::new(scratch.options(), host, window, cx));

    let ide_uploads = Paths::under(scratch.dir.path()).uploads_dir();
    let uploaded_dir = ide_uploads.join("ab".repeat(32));
    std::fs::create_dir_all(&uploaded_dir).expect("uploads dir");
    let uploaded = uploaded_dir.join("untrusted.pdf");
    std::fs::write(&uploaded, b"%PDF").expect("uploaded");

    let local_file = scratch.dir.path().join("project/notes.pdf");
    std::fs::write(&local_file, b"%PDF").expect("local");
    let office_doc = scratch.dir.path().join("project/deck.pptx");
    std::fs::write(&office_doc, b"PK").expect("office");

    let files = vec![pled_harness_types::FileRef {
        path: local_file.to_string_lossy().into_owned(),
        name: "notes.pdf".to_owned(),
        size: 4,
        kind: pled_harness_types::FileKind::Pdf,
    }];

    window
        .update(cx, |panel, window, cx| {
            let transcript = panel.shell().expect("ready").read(cx).transcript().clone();
            // Untrusted uploads under the embedded panel's custom uploads_dir are revealed,
            // never opened; local files outside it open through EmbedHost::open_file.
            assert_eq!(
                transcript.read(cx).user_file_click(&uploaded),
                crate::files::attach_chip::ChipClick::Reveal
            );
            assert_eq!(
                transcript.read(cx).user_file_click(&local_file),
                crate::files::attach_chip::ChipClick::Open
            );

            let on_chip_open = transcript
                .update(cx, |view, cx| view.user_file_on_open(&files, cx))
                .expect("local chip click handler");
            on_chip_open(0, window, cx);

            let on_tool_open = transcript
                .update(cx, |view, cx| view.tool_extras(0, cx).on_open_file)
                .expect("local tool open handler");
            on_tool_open(&office_doc.to_string_lossy(), window, cx);
        })
        .expect("window is open");

    assert_eq!(
        *recorder.files.borrow(),
        vec![
            FileTarget {
                path: local_file,
                line: None,
            },
            FileTarget {
                path: office_doc,
                line: None,
            },
        ]
    );
}

#[gpui::test]
fn add_attachment_shows_one_toast_on_rejection_and_one_when_full(cx: &mut TestAppContext) {
    let scratch = Scratch::new();
    let host: Rc<dyn EmbedHost> = Rc::new(Rc::new(Recorder::default()));
    let mut options = scratch.options().into_gui_options(Config::default());
    options.remote =
        Some(crate::remote::RemoteHost::new(&options.client.paths, "test").expect("host"));
    let folder = scratch.dir.path().join("project/inbox");
    std::fs::create_dir_all(&folder).expect("folder");
    let file = scratch.dir.path().join("project/note.txt");
    std::fs::write(&file, "hi").expect("file");

    let window = cx.add_window(|window, cx| {
        HarnessPanel::build(
            options,
            scratch.runtime.handle().clone(),
            Hosting::Embedded(host),
            None,
            window,
            cx,
        )
    });

    let attach_title = pled_harness_i18n::t!("shell-attach-failed");
    let clear_toasts = |cx: &mut TestAppContext| {
        window
            .update(cx, |panel, _, cx| {
                let app = panel.shell().expect("ready").read(cx).app().clone();
                app.update(cx, |app, _| app.core.toasts.clear());
            })
            .expect("clear toasts");
    };
    let attach_toasts = |cx: &mut TestAppContext| -> Vec<Option<String>> {
        window
            .read_with(cx, |panel, cx| {
                panel
                    .shell()
                    .expect("ready")
                    .read(cx)
                    .app()
                    .read(cx)
                    .core
                    .toasts
                    .iter()
                    .filter(|toast| toast.title == attach_title)
                    .map(|toast| toast.detail.clone())
                    .collect()
            })
            .expect("read toasts")
    };

    // Rejected remote folder: ComposerEvent::AttachRejected toasts the specific reason, and
    // Shell::add_attachment must not push a second generic fallback toast.
    clear_toasts(cx);
    window
        .update(cx, |panel, window, cx| {
            panel.add_attachment(Attachment::Path(folder.clone()), window, cx);
        })
        .expect("add folder");
    assert_eq!(
        attach_toasts(cx),
        vec![Some(
            crate::composer::AttachRejection::Folder {
                name: "inbox".to_owned(),
            }
            .message()
        )]
    );

    // Filling the composer to MAX_ATTACHMENTS succeeds silently; one more produces a single
    // fallback toast naming the path.
    clear_toasts(cx);
    window
        .update(cx, |panel, window, cx| {
            for _ in 0..crate::composer::chips::MAX_ATTACHMENTS {
                panel.add_attachment(Attachment::Path(file.clone()), window, cx);
            }
        })
        .expect("fill chips");
    assert!(attach_toasts(cx).is_empty());

    window
        .update(cx, |panel, window, cx| {
            panel.add_attachment(Attachment::Path(file.clone()), window, cx);
        })
        .expect("overflow chips");
    assert_eq!(attach_toasts(cx), vec![Some(file.display().to_string())]);
}
