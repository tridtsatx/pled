use std::path::Path;

use pled_harness_types::{PathKind, TOOL_OUTPUT_TAIL};

use super::*;

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir(dir.path().join("src")).expect("mkdir");
    std::fs::write(dir.path().join("src/main.rs"), "fn main() {}\n").expect("write");
    std::fs::write(dir.path().join(".env"), "KEY=1\n").expect("write");
    dir
}

#[test]
fn resolve_strips_prefixes_and_joins_relative_paths() {
    let cwd = Path::new("/work");
    assert_eq!(
        resolve(cwd, "pled://file/src/a.rs"),
        Path::new("/work/src/a.rs")
    );
    assert_eq!(
        resolve(cwd, "pled://file//tmp/a.html"),
        Path::new("/tmp/a.html")
    );
    assert_eq!(resolve(cwd, "file:///tmp/a"), Path::new("/tmp/a"));
    assert_eq!(resolve(cwd, "file://localhost/tmp/a"), Path::new("/tmp/a"));
    assert_eq!(resolve(cwd, " src/b.rs "), Path::new("/work/src/b.rs"));
}

#[test]
fn secrets_are_never_served() {
    let dir = project();
    let err = served(dir.path(), ".env", Caller::Local).expect_err("secret");
    assert!(err.contains("secrets"), "{err}");
    // A symlink is judged by where it points.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.path().join(".env"), dir.path().join("notes.txt"))
            .expect("symlink");
        assert!(served(dir.path(), "notes.txt", Caller::Local).is_err());
    }
}

#[test]
fn a_paired_device_sees_only_the_session_folder() {
    let dir = project();
    let outside = tempfile::NamedTempFile::new().expect("tmp");
    let outside = outside.path().to_string_lossy().into_owned();
    assert!(served(dir.path(), &outside, Caller::Local).is_ok());
    let err = served(dir.path(), &outside, Caller::Remote).expect_err("outside");
    assert!(err.contains("outside the session's folder"), "{err}");
    assert!(served(dir.path(), "src/main.rs", Caller::Remote).is_ok());
    // `..` cannot climb out either: the canonical path decides.
    assert!(served(&dir.path().join("src"), "../src/main.rs", Caller::Remote).is_ok());
    assert!(served(&dir.path().join("src"), "../../", Caller::Remote).is_err());
}

#[tokio::test]
async fn stat_reports_existing_paths_only() {
    let dir = project();
    let stats = stat_paths(
        dir.path().to_path_buf(),
        vec![
            "src".into(),
            "src/main.rs".into(),
            "missing.rs".into(),
            ".env".into(),
        ],
        Caller::Local,
    )
    .await;
    assert_eq!(stats.len(), 2);
    assert_eq!(stats[0].kind, PathKind::Dir);
    assert_eq!(stats[0].entries, 1);
    assert_eq!(stats[1].kind, PathKind::File);
    assert_eq!(stats[1].bytes, 13);
    assert_eq!(stats[1].asked, "src/main.rs");
}

#[tokio::test]
async fn read_pages_a_file_and_lists_a_folder() {
    let dir = project();
    let text: String = (0..100).map(|n| format!("line {n}\n")).collect();
    std::fs::write(dir.path().join("big.txt"), &text).expect("write");
    let cwd = dir.path().to_path_buf();

    let first = read_path(cwd.clone(), "big.txt".into(), 0, 64, false, Caller::Local)
        .await
        .expect("page");
    assert_eq!(first.offset, 0);
    assert!(first.text.ends_with('\n'));
    let next = first.next.expect("more");
    assert_eq!(next, first.text.len() as u64);
    assert_eq!(first.total_bytes, text.len() as u64);

    let last = read_path(
        cwd.clone(),
        "big.txt".into(),
        TOOL_OUTPUT_TAIL,
        64,
        false,
        Caller::Local,
    )
    .await
    .expect("tail");
    assert!(last.next.is_none());
    assert!(last.text.starts_with("line "));
    assert!(last.text.ends_with("line 99\n"));

    let listing = read_path(cwd.clone(), ".".into(), 0, 0, false, Caller::Local)
        .await
        .expect("dir");
    assert_eq!(listing.kind, PathKind::Dir);
    // Folders first, then names.
    assert_eq!(listing.entries[0].name, "src");
    assert!(listing.entries[0].dir);
    assert!(
        listing
            .entries
            .iter()
            .any(|e| e.name == "big.txt" && e.bytes > 0)
    );
}

#[tokio::test]
async fn binary_files_are_not_sent_as_text() {
    let dir = project();
    std::fs::write(dir.path().join("blob.bin"), [0u8, 1, 2, 0, 9]).expect("write");
    let page = read_path(
        dir.path().to_path_buf(),
        "blob.bin".into(),
        0,
        0,
        false,
        Caller::Local,
    )
    .await
    .expect("page");
    assert!(page.binary);
    assert!(page.text.is_empty());
    assert_eq!(page.total_bytes, 5);
}

#[tokio::test]
async fn remote_reads_send_pixels_only_on_request_and_keep_text_paged() {
    let dir = project();
    let cwd = dir.path().to_path_buf();
    let pixels = image::RgbaImage::from_pixel(2, 1, image::Rgba([1, 2, 3, 255]));
    pixels.save(cwd.join("shot.png")).expect("png");
    let page = read_path(cwd.clone(), "shot.png".into(), 0, 0, true, Caller::Remote)
        .await
        .expect("remote image");
    assert!(page.binary && page.text.is_empty() && page.next.is_none());
    let bytes = BASE64_STANDARD
        .decode(page.image_base64.expect("pixels"))
        .expect("base64");
    assert_eq!(
        image::load_from_memory(&bytes).expect("image").to_rgba8(),
        pixels
    );

    let page = read_path(cwd.clone(), "shot.png".into(), 0, 0, false, Caller::Remote)
        .await
        .expect("ordinary binary page");
    assert!(page.binary && page.image_base64.is_none());
    let text = read_path(cwd, "src/main.rs".into(), 0, 0, false, Caller::Remote)
        .await
        .expect("remote text");
    assert_eq!(text.text, "fn main() {}\n");
    assert!(text.image_base64.is_none());
}

#[tokio::test]
async fn remote_images_obey_root_secrets_and_encoded_and_decoded_limits() {
    use pled_harness_image::prepare::{MAX_INPUT_BYTES, MAX_INPUT_SIDE};

    let dir = project();
    let cwd = dir.path();
    let outside = tempfile::tempdir().expect("outside");
    let png = image::RgbaImage::new(1, 1);
    let other = outside.path().join("outside.png");
    png.save(&other).expect("png");
    png.save_with_format(cwd.join(".env"), image::ImageFormat::Png)
        .expect("secret png");
    File::create(cwd.join("huge.png"))
        .expect("file")
        .set_len(MAX_INPUT_BYTES as u64 + 1)
        .expect("sparse file");
    image::RgbaImage::new(MAX_INPUT_SIDE + 1, 1)
        .save(cwd.join("wide.png"))
        .expect("wide png");
    let read = |path: &Path| {
        read_path(
            cwd.to_owned(),
            path.to_string_lossy().into_owned(),
            0,
            0,
            true,
            Caller::Remote,
        )
    };
    assert!(read(&other).await.expect_err("outside").contains("outside"));
    assert!(
        read(Path::new(".env"))
            .await
            .expect_err("secret")
            .contains("secrets")
    );
    assert!(
        read(Path::new("huge.png"))
            .await
            .expect_err("bytes")
            .contains("limit")
    );
    assert!(
        read(Path::new("wide.png"))
            .await
            .expect_err("dimensions")
            .contains("pixels")
    );
    #[cfg(unix)]
    for target in [other, cwd.join(".env")] {
        let link = cwd
            .join(target.file_name().expect("name"))
            .with_extension("link.png");
        std::os::unix::fs::symlink(target, &link).expect("symlink");
        assert!(read(&link).await.is_err());
    }
}

#[test]
fn shown_paths_carry_no_windows_verbatim_prefix() {
    // `canonicalize` on Windows answers `\\?\C:\x`; a client builds `file://` URLs from it.
    assert_eq!(shown(Path::new(r"\\?\C:\work\a.html")), r"C:\work\a.html");
    assert_eq!(
        shown(Path::new(r"\\?\UNC\srv\share\a.html")),
        r"\\srv\share\a.html"
    );
    assert_eq!(shown(Path::new("/work/a.html")), "/work/a.html");
}

#[cfg(unix)]
#[test]
fn read_window_rejects_non_regular_files() {
    let err = read_window(Path::new("/dev/zero"), 0, 64).expect_err("device node must fail");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
}
