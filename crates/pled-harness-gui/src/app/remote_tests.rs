use std::path::PathBuf;
use std::sync::Arc;

use pled_harness_types::ImageSource;

use super::images_for_host;
use crate::app::{ImageSlot, plan_images};
use crate::composer::ComposerImage;

fn dropped_file() -> ComposerImage {
    ComposerImage {
        bytes: Arc::from(&b"\x89PNG fake"[..]),
        mime: "image/png".to_owned(),
        name: Some("shot.png".to_owned()),
        path: Some(PathBuf::from("/home/me/shot.png")),
        uploaded: None,
    }
}

#[test]
fn a_local_daemon_reads_the_file_itself() {
    let (slots, warnings) = plan_images(images_for_host(vec![dropped_file()], false), false);
    assert!(warnings.is_empty());
    assert!(
        matches!(&slots[..], [ImageSlot::Ready(ImageSource::Path(path))] if path.ends_with("shot.png"))
    );
}

#[test]
fn a_remote_host_uploads_the_bytes_in_chunks() {
    let (slots, warnings) = plan_images(images_for_host(vec![dropped_file()], true), true);
    assert!(warnings.is_empty());
    match &slots[..] {
        [ImageSlot::UploadBytes { name, mime, bytes }] => {
            assert_eq!(name, "shot.png");
            assert_eq!(mime, "image/png");
            assert_eq!(bytes.as_ref(), b"\x89PNG fake");
        }
        other => panic!("expected upload slot, got {other:?}"),
    }

    // A path without bytes cannot reach the host: dropped with a warning, never sent as a path.
    let empty = ComposerImage {
        bytes: Arc::from(&b""[..]),
        ..dropped_file()
    };
    let (slots, warnings) = plan_images(images_for_host(vec![empty], true), true);
    assert!(slots.is_empty());
    assert_eq!(warnings.len(), 1);
}
