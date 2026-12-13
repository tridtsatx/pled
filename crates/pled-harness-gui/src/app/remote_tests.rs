use std::path::PathBuf;
use std::sync::Arc;

use pled_harness_types::ImageSource;

use super::images_for_host;
use crate::app::convert_composer_images;
use crate::composer::ComposerImage;

fn dropped_file() -> ComposerImage {
    ComposerImage {
        bytes: Arc::from(&b"\x89PNG fake"[..]),
        mime: "image/png".to_owned(),
        name: Some("shot.png".to_owned()),
        path: Some(PathBuf::from("/home/me/shot.png")),
    }
}

#[test]
fn a_local_daemon_reads_the_file_itself() {
    let (sources, warnings) = convert_composer_images(images_for_host(vec![dropped_file()], false));
    assert!(warnings.is_empty());
    assert!(matches!(&sources[..], [ImageSource::Path(path)] if path.ends_with("shot.png")));
}

#[test]
fn a_remote_host_gets_the_bytes() {
    let (sources, warnings) = convert_composer_images(images_for_host(vec![dropped_file()], true));
    assert!(warnings.is_empty());
    match &sources[..] {
        [ImageSource::Bytes { mime, data }] => {
            assert_eq!(mime, "image/png");
            assert_eq!(data.as_slice(), b"\x89PNG fake");
        }
        other => panic!("expected the bytes, got {other:?}"),
    }

    // A path without bytes cannot reach the host: dropped with a warning, never sent as a path.
    let empty = ComposerImage {
        bytes: Arc::from(&b""[..]),
        ..dropped_file()
    };
    let (sources, warnings) = convert_composer_images(images_for_host(vec![empty], true));
    assert!(sources.is_empty());
    assert_eq!(warnings.len(), 1);
}
