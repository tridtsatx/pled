use std::path::PathBuf;
use std::sync::Arc;

use gpui::{AppContext as _, TestAppContext};
use pled_harness_types::{Config, SessionId};

use super::{MAX_DRAFTS, SessionDraft, SessionDraftStore};
use crate::app::theme_mode_for_config;
use crate::composer::Composer;
use crate::composer::chips::{AttachmentKind, AttachmentList};
use crate::composer::types::ComposerImage;
use crate::theme::Theme;

fn sid(name: &str) -> SessionId {
    SessionId::from(name.to_owned())
}

fn text_draft(text: &str) -> SessionDraft {
    let end = text.len();
    SessionDraft::new(text.to_owned(), AttachmentList::new(), end..end)
}

fn tiny_png() -> Vec<u8> {
    // Minimal 1x1 PNG header+IHDR+IDAT+IEND bytes recognized by gpui::ImageFormat::Png.
    vec![
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
        0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00,
        0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49,
        0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ]
}

#[test]
fn stash_and_take_round_trip_preserves_text_cursor_and_attachments() {
    let mut store = SessionDraftStore::new();
    let mut attachments = AttachmentList::new();
    attachments.push_file(PathBuf::from("/tmp/report.txt"), Some(42), false);
    attachments.push_image(ComposerImage {
        bytes: Arc::from(tiny_png()),
        mime: "image/png".to_owned(),
        name: Some("shot.png".to_owned()),
        path: None,
        uploaded: None,
    });
    attachments.push_pasted_text("line1\nline2\nline3".to_owned());

    let draft = SessionDraft::new("hello world".to_owned(), attachments, 2..7);
    store.stash(sid("s-1"), draft);

    assert_eq!(store.len(), 1);
    assert!(store.contains(&sid("s-1")));

    let restored = store.take(&sid("s-1")).expect("draft present");
    assert_eq!(restored.text, "hello world");
    assert_eq!(restored.cursor_range, 2..7);
    assert_eq!(restored.attachments.len(), 3);
    assert!(matches!(
        restored.attachments.items()[0].kind,
        AttachmentKind::File { .. }
    ));
    assert!(matches!(
        restored.attachments.items()[1].kind,
        AttachmentKind::Image(_)
    ));
    assert!(matches!(
        restored.attachments.items()[2].kind,
        AttachmentKind::PastedText { .. }
    ));

    // Taking removes the entry.
    assert!(store.is_empty());
    assert!(store.take(&sid("s-1")).is_none());
}

#[test]
fn empty_draft_drops_existing_entry_and_never_inserts() {
    let mut store = SessionDraftStore::new();
    store.stash(sid("empty"), text_draft(""));
    assert!(store.is_empty());
    assert!(!store.contains(&sid("empty")));

    store.stash(sid("s-1"), text_draft("keep me"));
    assert_eq!(store.len(), 1);

    // Overwriting with an empty draft deletes the stored entry.
    store.stash(sid("s-1"), text_draft(""));
    assert!(store.is_empty());
    assert!(store.take(&sid("s-1")).is_none());
}

#[test]
fn lru_evicts_oldest_and_refreshes_re_stashed_entry() {
    let mut store = SessionDraftStore::with_capacity(MAX_DRAFTS);
    for i in 0..MAX_DRAFTS {
        store.stash(sid(&format!("s-{i}")), text_draft(&format!("draft {i}")));
    }
    assert_eq!(store.len(), MAX_DRAFTS);

    // Refresh s-0 by re-stashing it; s-1 becomes the least recently used entry.
    store.stash(sid("s-0"), text_draft("draft 0 updated"));
    assert_eq!(store.len(), MAX_DRAFTS);

    // Adding one more evicts s-1 while keeping s-0.
    store.stash(sid("s-new"), text_draft("newest"));
    assert_eq!(store.len(), MAX_DRAFTS);
    assert!(!store.contains(&sid("s-1")));
    assert_eq!(
        store.peek(&sid("s-0")).map(|d| d.text.as_str()),
        Some("draft 0 updated")
    );
    assert!(store.contains(&sid("s-new")));

    // Explicit remove drops an entry cleanly.
    assert!(store.remove(&sid("s-new")).is_some());
    assert!(!store.contains(&sid("s-new")));
    assert!(store.remove(&sid("s-new")).is_none());
}

#[test]
fn zero_capacity_store_retains_nothing() {
    let mut store = SessionDraftStore::with_capacity(0);
    store.stash(sid("a"), text_draft("hello"));
    assert!(store.is_empty());
    assert_eq!(store.max_entries(), 0);
}

#[gpui::test]
fn switching_sessions_a_to_b_to_a_preserves_both_and_releases_image_previews(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| Theme::init(theme_mode_for_config(&Config::default()), cx));
    let window = cx.add_empty_window();

    window.update(|window, cx| {
        let composer = cx.new(|cx| Composer::new(window, cx));
        let a = sid("session-a");
        let b = sid("session-b");

        composer.update(cx, |composer, cx| {
            // Attach to A, enter draft text and an image preview.
            composer.switch_draft_session(Some(a.clone()), cx);
            assert_eq!(composer.active_draft_session(), Some(&a));
            composer.set_text("Draft for A", cx);
            let id = composer
                .attachments
                .push_image(ComposerImage {
                    bytes: Arc::from(tiny_png()),
                    mime: "image/png".to_owned(),
                    name: Some("a.png".to_owned()),
                    path: None,
                    uploaded: None,
                })
                .expect("image attached");
            let preview = composer
                .attachments
                .get(id)
                .and_then(|c| c.as_image())
                .and_then(ComposerImage::to_gpui_image)
                .expect("preview built");
            composer.image_previews.insert(id, preview);
            assert_eq!(composer.image_preview_count(), 1);

            // Switch A -> B: A is stashed, image previews are cleared, composer starts blank for B.
            composer.switch_draft_session(Some(b.clone()), cx);
            assert_eq!(composer.active_draft_session(), Some(&b));
            assert_eq!(composer.text(), "");
            assert_eq!(composer.image_preview_count(), 0);
            assert_eq!(composer.stored_draft_count(), 1);

            composer.set_text("Draft for B", cx);
            assert!(
                composer
                    .attachments
                    .push_pasted_text("pasted body".to_owned())
                    .is_some()
            );

            // Switch B -> A: B is stashed, A's text and image preview are restored.
            composer.switch_draft_session(Some(a.clone()), cx);
            assert_eq!(composer.active_draft_session(), Some(&a));
            assert_eq!(composer.text(), "Draft for A");
            assert_eq!(composer.attachments.len(), 1);
            assert_eq!(composer.image_preview_count(), 1);
            assert!(composer.draft_has_chip(|c| matches!(c.kind, AttachmentKind::Image(_))));

            // Switch A -> B: B's text and pasted chip are restored.
            composer.switch_draft_session(Some(b.clone()), cx);
            assert_eq!(composer.text(), "Draft for B");
            assert!(
                composer.draft_has_chip(|c| matches!(c.kind, AttachmentKind::PastedText { .. }))
            );
            assert_eq!(composer.image_preview_count(), 0);

            // Clearing B and switching back to A drops B's stored entry.
            composer.clear(cx);
            composer.switch_draft_session(Some(a.clone()), cx);
            assert_eq!(composer.stored_draft_count(), 0);
            assert_eq!(composer.text(), "Draft for A");

            // Removing an inactive draft is safe and leaves active state alone.
            assert!(composer.remove_session_draft(&b).is_none());
            assert_eq!(composer.text(), "Draft for A");
        });
    });
}
