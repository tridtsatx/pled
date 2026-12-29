use std::collections::HashMap;

use crate::UpdateError;
use crate::install::{Progress, install, install_with_progress};
use crate::listing::Release;
use crate::testing::{Server, client, fake_binary, installed_exe, sha256_hex};

const NAME: &str = "pled-harness-1.2.0-x86_64-linux-v3";

fn release(binary: &[u8], listed_sha: Option<String>) -> Release {
    Release {
        name: NAME.into(),
        version: "1.2.0".into(),
        variant: "v3".into(),
        size: Some(binary.len() as u64),
        sha256: listed_sha,
    }
}

fn routes(binary: &[u8], sha_file: Option<String>) -> HashMap<String, Vec<u8>> {
    let mut routes = HashMap::from([(format!("/download/{NAME}"), binary.to_vec())]);
    if let Some(text) = sha_file {
        routes.insert(format!("/download/{NAME}.sha256"), text.into_bytes());
    }
    routes
}

fn installed_text(exe: &std::path::Path) -> Vec<u8> {
    std::fs::read(exe).expect("read exe")
}

/// Nothing but the exe is left in the directory (no temp files).
fn only_exe_left(dir: &std::path::Path) {
    let names: Vec<_> = std::fs::read_dir(dir)
        .expect("read dir")
        .map(|e| e.expect("entry").file_name())
        .collect();
    assert_eq!(names, vec![std::ffi::OsString::from("pled")]);
}

#[tokio::test]
async fn the_exe_is_replaced_after_a_verified_download() {
    let binary = fake_binary("1.2.0");
    let sha_file = format!("{}  {NAME}\n", sha256_hex(&binary));
    let server = Server::start(routes(&binary, Some(sha_file))).await;
    let dir = tempfile::tempdir().expect("dir");
    let exe = installed_exe(dir.path());

    let done = install(&client(), &server.base, &release(&binary, None), &exe)
        .await
        .expect("install");

    assert_eq!(done.version, "1.2.0");
    assert_eq!(installed_text(&exe), binary);
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(&exe).expect("meta").permissions().mode();
    assert_eq!(mode & 0o777, 0o755);
    only_exe_left(dir.path());
    assert_eq!(server.hits(&format!("/download/{NAME}.sha256")), 1);
}

#[tokio::test]
async fn the_listings_sha_is_enough_and_the_sha_file_is_not_fetched() {
    let binary = fake_binary("1.2.0");
    let server = Server::start(routes(&binary, None)).await;
    let dir = tempfile::tempdir().expect("dir");
    let exe = installed_exe(dir.path());

    install(
        &client(),
        &server.base,
        &release(&binary, Some(sha256_hex(&binary))),
        &exe,
    )
    .await
    .expect("install");

    assert_eq!(installed_text(&exe), binary);
    assert_eq!(server.hits(&format!("/download/{NAME}.sha256")), 0);
}

#[tokio::test]
async fn a_sha_mismatch_replaces_nothing() {
    let binary = fake_binary("1.2.0");
    let wrong = format!("{}  {NAME}\n", sha256_hex(b"something else"));
    let server = Server::start(routes(&binary, Some(wrong))).await;
    let dir = tempfile::tempdir().expect("dir");
    let exe = installed_exe(dir.path());
    let before = installed_text(&exe);

    let err = install(&client(), &server.base, &release(&binary, None), &exe)
        .await
        .expect_err("mismatch");

    assert!(matches!(err, UpdateError::Mismatch(_)), "{err}");
    assert_eq!(installed_text(&exe), before);
    only_exe_left(dir.path());
}

#[tokio::test]
async fn a_binary_that_reports_another_version_replaces_nothing() {
    let binary = fake_binary("1.9.9");
    let sha = sha256_hex(&binary);
    let server = Server::start(routes(&binary, None)).await;
    let dir = tempfile::tempdir().expect("dir");
    let exe = installed_exe(dir.path());
    let before = installed_text(&exe);

    let err = install(&client(), &server.base, &release(&binary, Some(sha)), &exe)
        .await
        .expect_err("version mismatch");

    assert!(matches!(err, UpdateError::BadBinary { .. }), "{err}");
    assert_eq!(installed_text(&exe), before);
    only_exe_left(dir.path());
}

#[tokio::test]
async fn a_binary_that_does_not_run_replaces_nothing() {
    let binary = b"not an executable at all".to_vec();
    let sha = sha256_hex(&binary);
    let server = Server::start(routes(&binary, None)).await;
    let dir = tempfile::tempdir().expect("dir");
    let exe = installed_exe(dir.path());
    let before = installed_text(&exe);

    let err = install(&client(), &server.base, &release(&binary, Some(sha)), &exe)
        .await
        .expect_err("cannot run");

    assert!(matches!(err, UpdateError::BadBinary { .. }), "{err}");
    assert_eq!(installed_text(&exe), before);
    only_exe_left(dir.path());
}

#[tokio::test]
async fn a_size_that_disagrees_with_the_listing_replaces_nothing() {
    let binary = fake_binary("1.2.0");
    let sha = sha256_hex(&binary);
    let server = Server::start(routes(&binary, None)).await;
    let dir = tempfile::tempdir().expect("dir");
    let exe = installed_exe(dir.path());
    let before = installed_text(&exe);
    let mut wrong_size = release(&binary, Some(sha));
    wrong_size.size = Some(binary.len() as u64 - 1);

    let err = install(&client(), &server.base, &wrong_size, &exe)
        .await
        .expect_err("size");

    assert!(matches!(err, UpdateError::Mismatch(_)), "{err}");
    assert_eq!(installed_text(&exe), before);
    only_exe_left(dir.path());
}

#[tokio::test]
async fn a_missing_download_is_an_http_error() {
    let server = Server::start(HashMap::new()).await;
    let dir = tempfile::tempdir().expect("dir");
    let exe = installed_exe(dir.path());
    let err = install(
        &client(),
        &server.base,
        &release(b"x", Some(sha256_hex(b"x"))),
        &exe,
    )
    .await
    .expect_err("404");
    assert!(matches!(err, UpdateError::Status(404)), "{err}");
    only_exe_left(dir.path());
}

#[tokio::test]
async fn an_unwritable_dir_fails_before_anything_is_downloaded() {
    use std::os::unix::fs::PermissionsExt;
    let binary = fake_binary("1.2.0");
    let sha = sha256_hex(&binary);
    let server = Server::start(routes(&binary, None)).await;
    let dir = tempfile::tempdir().expect("dir");
    let exe = installed_exe(dir.path());
    let before = installed_text(&exe);
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o555)).expect("chmod");

    let result = install(&client(), &server.base, &release(&binary, Some(sha)), &exe).await;

    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).expect("restore");
    assert_eq!(installed_text(&exe), before);
    if !crate::testing::is_root() {
        assert!(matches!(result, Err(UpdateError::Io { .. })), "{result:?}");
        assert_eq!(server.hits(&format!("/download/{NAME}")), 0);
    }
}

#[tokio::test]
async fn a_disk_image_is_never_written_over_a_binary() {
    // The macOS release is a .dmg for the installer; nothing may replace an exe with it.
    let dir = tempfile::tempdir().expect("dir");
    let exe = installed_exe(dir.path());
    let before = installed_text(&exe);
    let mut image = release(b"image", None);
    image.name = "pled-harness-1.2.0-aarch64-macos.dmg".into();
    image.variant = "macos".into();

    let err = install(&client(), "http://127.0.0.1:1", &image, &exe)
        .await
        .expect_err("refused");

    assert!(matches!(err, UpdateError::NotABinary(_)), "{err}");
    assert_eq!(installed_text(&exe), before);
    only_exe_left(dir.path());
}

#[tokio::test]
async fn a_foreign_exe_appearing_during_download_is_not_swapped_out() {
    use crate::ownership::Ownership;

    let binary = fake_binary("1.2.0");
    let server = Server::start(routes(&binary, None)).await;
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("pled.exe");
    let ide = b"MZ\0Pled IDE";
    let result = install_with_progress(
        &client(),
        &server.base,
        &release(&binary, Some(sha256_hex(&binary))),
        &exe,
        |step| {
            if step == Progress::Verify {
                std::fs::write(&exe, ide).unwrap();
            }
        },
        |_| {
            if Ownership::windows_exe(&exe).unwrap() == Ownership::Foreign {
                return Err(UpdateError::Mismatch("foreign target".into()));
            }
            Ok(())
        },
    )
    .await;
    assert!(matches!(result, Err(UpdateError::Mismatch(reason)) if reason == "foreign target"));
    assert_eq!(installed_text(&exe), ide);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[tokio::test]
async fn a_first_install_reports_its_progress_in_order() {
    let binary = fake_binary("1.2.0");
    let server = Server::start(routes(&binary, None)).await;
    let dir = tempfile::tempdir().expect("dir");
    // Nothing is installed yet.
    let exe = dir.path().join("pled");
    let mut seen = Vec::new();

    install_with_progress(
        &client(),
        &server.base,
        &release(&binary, Some(sha256_hex(&binary))),
        &exe,
        |step| seen.push(step),
        |_| Ok::<_, UpdateError>(()),
    )
    .await
    .expect("install");

    assert_eq!(installed_text(&exe), binary);
    only_exe_left(dir.path());
    let size = binary.len() as u64;
    assert_eq!(
        seen.last(),
        Some(&Progress::Place),
        "the last step is the move: {seen:?}"
    );
    assert_eq!(seen[seen.len() - 2], Progress::Verify);
    assert_eq!(
        seen[seen.len() - 3],
        Progress::Download {
            done: size,
            total: Some(size)
        }
    );
    assert!(
        seen[..seen.len() - 2]
            .iter()
            .all(|step| matches!(step, Progress::Download { .. })),
        "{seen:?}"
    );
}

#[tokio::test]
async fn a_stalled_download_times_out_per_chunk() {
    use std::time::{Duration, Instant};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    let server = tokio::spawn(async move {
        let Ok((mut socket, _)) = listener.accept().await else {
            return;
        };
        let mut request = Vec::new();
        let mut buf = [0u8; 1024];
        while !request.windows(4).any(|w| w == b"\r\n\r\n") {
            match socket.read(&mut buf).await {
                Ok(0) | Err(_) => return,
                Ok(n) => request.extend_from_slice(&buf[..n]),
            }
        }
        let raw = b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\npartial";
        let _ = socket.write_all(raw).await;
        let _ = socket.flush().await;
        tokio::time::sleep(Duration::from_secs(30)).await;
    });

    // `client()` has no per-read timeout, so `stream_download`'s own stall cap must fire.
    let mut response = client()
        .get(format!("http://{addr}/download/{NAME}"))
        .send()
        .await
        .expect("headers arrive");
    let mut temp = tempfile::tempfile().expect("tempfile");
    let started = Instant::now();
    let err = crate::install::stream_download(
        &mut response,
        Some(1000),
        &mut temp,
        &mut |_| {},
        Duration::from_millis(100),
        Duration::from_secs(10),
    )
    .await
    .expect_err("stalled download must time out");
    let elapsed = started.elapsed();
    server.abort();

    assert!(
        matches!(err, UpdateError::Timeout),
        "expected UpdateError::Timeout, got {err:?}"
    );
    assert!(
        elapsed < Duration::from_secs(2),
        "stalled download must fail at chunk timeout, took {elapsed:?}"
    );
}

#[tokio::test]
async fn a_three_binary_tarball_bundle_is_verified_and_swapped() {
    use flate2::Compression;
    use flate2::write::GzEncoder;

    let mut archive_bytes = Vec::new();
    {
        let enc = GzEncoder::new(&mut archive_bytes, Compression::default());
        let mut tar = tar::Builder::new(enc);
        let binaries = [
            ("pled", b"#!/bin/sh\necho 'pled 1.3.0'\n".as_slice()),
            (
                "pled-daemon",
                b"#!/bin/sh\necho 'pled-daemon 1.3.0'\n".as_slice(),
            ),
            (
                "pled-doc-worker",
                b"#!/bin/sh\necho 'pled-doc-worker 1.3.0'\n".as_slice(),
            ),
        ];
        for (name, body) in binaries {
            let mut header = tar::Header::new_gnu();
            header.set_size(body.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            tar.append_data(&mut header, name, body).expect("append");
        }
        tar.into_inner()
            .expect("finish tar")
            .finish()
            .expect("gzip");
    }

    let bundle_name = "pled-harness-1.3.0-x86_64-linux-v3.tar.gz";
    let sha = sha256_hex(&archive_bytes);
    let server = Server::start(HashMap::from([(
        format!("/download/{bundle_name}"),
        archive_bytes.clone(),
    )]))
    .await;
    let dir = tempfile::tempdir().expect("dir");
    let exe = installed_exe(dir.path());
    let rel = Release {
        name: bundle_name.into(),
        version: "1.3.0".into(),
        variant: "v3".into(),
        size: Some(archive_bytes.len() as u64),
        sha256: Some(sha),
    };

    let done = install(&client(), &server.base, &rel, &exe)
        .await
        .expect("bundle install");
    assert_eq!(done.version, "1.3.0");
    assert_eq!(
        String::from_utf8(installed_text(&exe)).expect("utf8"),
        "#!/bin/sh\necho 'pled 1.3.0'\n"
    );
    assert_eq!(
        String::from_utf8(installed_text(&dir.path().join("pled-daemon"))).expect("utf8"),
        "#!/bin/sh\necho 'pled-daemon 1.3.0'\n"
    );
    assert_eq!(
        String::from_utf8(installed_text(&dir.path().join("pled-doc-worker"))).expect("utf8"),
        "#!/bin/sh\necho 'pled-doc-worker 1.3.0'\n"
    );
    let mut names: Vec<_> = std::fs::read_dir(dir.path())
        .expect("read dir")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, vec!["pled", "pled-daemon", "pled-doc-worker"]);
}

#[tokio::test]
async fn bundle_install_invoked_from_pled_daemon_never_overwrites_daemon_with_pled() {
    use flate2::Compression;
    use flate2::write::GzEncoder;

    let mut archive_bytes = Vec::new();
    {
        let enc = GzEncoder::new(&mut archive_bytes, Compression::default());
        let mut tar = tar::Builder::new(enc);
        let binaries = [
            ("pled", b"#!/bin/sh\necho 'pled 1.3.1'\n".as_slice()),
            (
                "pled-daemon",
                b"#!/bin/sh\necho 'pled-daemon 1.3.1'\n".as_slice(),
            ),
            (
                "pled-doc-worker",
                b"#!/bin/sh\necho 'pled-doc-worker 1.3.1'\n".as_slice(),
            ),
        ];
        for (name, body) in binaries {
            let mut header = tar::Header::new_gnu();
            header.set_size(body.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            tar.append_data(&mut header, name, body).expect("append");
        }
        tar.into_inner()
            .expect("finish tar")
            .finish()
            .expect("gzip");
    }

    let bundle_name = "pled-harness-1.3.1-x86_64-linux-v3.tar.gz";
    let sha = sha256_hex(&archive_bytes);
    let server = Server::start(HashMap::from([(
        format!("/download/{bundle_name}"),
        archive_bytes.clone(),
    )]))
    .await;
    let dir = tempfile::tempdir().expect("dir");
    // Simulate Core::request_update running inside pled-daemon.
    let daemon_exe = dir.path().join("pled-daemon");
    std::fs::write(&daemon_exe, b"#!/bin/sh\necho 'pled-daemon 1.3.0'\n").expect("seed daemon");
    let pled_exe = dir.path().join("pled");
    std::fs::write(&pled_exe, b"#!/bin/sh\necho 'pled 1.3.0'\n").expect("seed pled");
    let rel = Release {
        name: bundle_name.into(),
        version: "1.3.1".into(),
        variant: "v3".into(),
        size: Some(archive_bytes.len() as u64),
        sha256: Some(sha),
    };

    let done = install(&client(), &server.base, &rel, &daemon_exe)
        .await
        .expect("in-daemon bundle install");
    assert_eq!(done.version, "1.3.1");
    assert_eq!(done.path, pled_exe);
    assert_eq!(
        String::from_utf8(installed_text(&pled_exe)).expect("utf8"),
        "#!/bin/sh\necho 'pled 1.3.1'\n"
    );
    assert_eq!(
        String::from_utf8(installed_text(&daemon_exe)).expect("utf8"),
        "#!/bin/sh\necho 'pled-daemon 1.3.1'\n"
    );
    assert_eq!(
        String::from_utf8(installed_text(&dir.path().join("pled-doc-worker"))).expect("utf8"),
        "#!/bin/sh\necho 'pled-doc-worker 1.3.1'\n"
    );
}

#[tokio::test]
async fn nightly_bundle_install_fetches_from_download_nightly_prefix() {
    use flate2::Compression;
    use flate2::write::GzEncoder;

    let mut archive_bytes = Vec::new();
    {
        let enc = GzEncoder::new(&mut archive_bytes, Compression::default());
        let mut tar = tar::Builder::new(enc);
        for (name, body) in [
            (
                "pled",
                b"#!/bin/sh\necho 'pled 1.3.1-nightly.20261229'\n".as_slice(),
            ),
            (
                "pled-daemon",
                b"#!/bin/sh\necho 'pled-daemon 1.3.1-nightly.20261229'\n".as_slice(),
            ),
            (
                "pled-doc-worker",
                b"#!/bin/sh\necho 'pled-doc-worker 1.3.1-nightly.20261229'\n".as_slice(),
            ),
        ] {
            let mut header = tar::Header::new_gnu();
            header.set_size(body.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            tar.append_data(&mut header, name, body).expect("append");
        }
        tar.into_inner()
            .expect("finish tar")
            .finish()
            .expect("gzip");
    }

    let bundle_name = "pled-harness-1.3.1-nightly.20261229-x86_64-linux-v3.tar.gz";
    let sha = sha256_hex(&archive_bytes);
    let server = Server::start(HashMap::from([(
        format!("/download/nightly/{bundle_name}"),
        archive_bytes.clone(),
    )]))
    .await;
    let dir = tempfile::tempdir().expect("dir");
    let daemon_exe = dir.path().join("pled-daemon");
    std::fs::write(&daemon_exe, b"#!/bin/sh\necho 'pled-daemon 1.3.1'\n").expect("seed");
    let rel = Release {
        name: bundle_name.into(),
        version: "1.3.1-nightly.20261229".into(),
        variant: "v3".into(),
        size: Some(archive_bytes.len() as u64),
        sha256: Some(sha),
    };

    let done = crate::install_for_channel(
        &client(),
        &server.base,
        pled_harness_types::UpdateChannel::Nightly,
        &rel,
        &daemon_exe,
    )
    .await
    .expect("nightly install");
    assert_eq!(done.version, "1.3.1-nightly.20261229");
    assert_eq!(
        String::from_utf8(installed_text(&dir.path().join("pled"))).expect("utf8"),
        "#!/bin/sh\necho 'pled 1.3.1-nightly.20261229'\n"
    );
    assert_eq!(
        String::from_utf8(installed_text(&daemon_exe)).expect("utf8"),
        "#!/bin/sh\necho 'pled-daemon 1.3.1-nightly.20261229'\n"
    );
    assert_eq!(
        String::from_utf8(installed_text(&dir.path().join("pled-doc-worker"))).expect("utf8"),
        "#!/bin/sh\necho 'pled-doc-worker 1.3.1-nightly.20261229'\n"
    );
}

#[test]
fn swap_all_rolls_back_earlier_targets_when_a_later_replace_fails() {
    let dir = tempfile::tempdir().expect("dir");
    let first_target = dir.path().join("pled-daemon");
    // Missing parent directory makes persist() fail deterministically even under root.
    let second_target = dir.path().join("missing-subdir").join("pled");
    std::fs::write(&first_target, b"old-daemon").expect("seed first");

    let first_new = tempfile::NamedTempFile::new_in(dir.path()).expect("tmp1");
    std::fs::write(first_new.path(), b"new-daemon").expect("write1");
    let second_new = tempfile::NamedTempFile::new_in(dir.path()).expect("tmp2");
    std::fs::write(second_new.path(), b"new-pled").expect("write2");

    let err = crate::install::swap_all(vec![
        (first_new.into_temp_path(), first_target.clone()),
        (second_new.into_temp_path(), second_target.clone()),
    ])
    .expect_err("missing parent directory must make swap_all fail");
    assert!(!err.to_string().is_empty());
    assert_eq!(
        std::fs::read(&first_target).expect("read restored first"),
        b"old-daemon"
    );
    assert!(!second_target.exists());
}
