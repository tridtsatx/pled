use super::listing::{newest, parse, parse_name};

#[test]
fn names_of_every_variant_parse() {
    assert_eq!(
        parse_name("pled-harness-1.1.0-x86_64-linux-v4"),
        Some(("1.1.0".into(), "v4".into()))
    );
    assert_eq!(
        parse_name("pled-harness-10.2.3-x86_64-linux-musl"),
        Some(("10.2.3".into(), "musl".into()))
    );
    assert_eq!(
        parse_name("pled-harness-1.2.0-aarch64-macos.dmg"),
        Some(("1.2.0".into(), "macos".into()))
    );
}

#[test]
fn windows_assets_are_namespaced_and_keep_linux_names_apart() {
    assert_eq!(
        parse_name("pled-harness-1.3.0-x86_64-windows-v3.exe"),
        Some(("1.3.0".into(), "windows-v3".into()))
    );
    assert_eq!(
        parse_name("pled-harness-1.3.0-x86_64-windows-v2.exe"),
        Some(("1.3.0".into(), "windows-v2".into()))
    );
    // A Linux asset of the same version is still its own variant.
    assert_eq!(
        parse_name("pled-harness-1.3.0-x86_64-linux-v3"),
        Some(("1.3.0".into(), "v3".into()))
    );
    assert_eq!(
        parse_name("pled-harness-1.3.0-x86_64-linux-v3.tar.gz"),
        Some(("1.3.0".into(), "v3".into()))
    );
    assert_eq!(
        parse_name("pled-harness-1.3.0-x86_64-windows-v3.zip"),
        Some(("1.3.0".into(), "windows-v3".into()))
    );
    let json = r#"{"files":[
        {"name":"pled-harness-1.3.0-x86_64-linux-v3"},
        {"name":"pled-harness-1.3.0-x86_64-linux-v3.tar.gz"}
    ]}"#;
    let releases = parse(json).expect("parse");
    assert_eq!(
        newest(&releases, "v3").map(|r| r.name.as_str()),
        Some("pled-harness-1.3.0-x86_64-linux-v3.tar.gz")
    );
}

#[test]
fn other_files_are_not_releases() {
    for name in [
        "pled-harness-1.1.0-x86_64-linux-v4.sha256",
        "pled-harness-src-1.1.0.tar.gz",
        "pled-harness-1.2.0-rc1-x86_64-linux-v4",
        "pled-harness-1.1.0-aarch64-macos-v4",
        "pled-harness-1.2.0-aarch64-macos.dmg.sha256",
        "pled-harness-1.2.0-rc1-aarch64-macos.dmg",
        "pled-harness--aarch64-macos.dmg",
        "pled-harness-x.y-x86_64-linux-v3",
        "pled-harness--x86_64-linux-v3",
        "pled-harness-1.1.0-x86_64-linux-",
        // The installer: published beside the builds, never a build itself.
        "pled-harness-1.2.0-x86_64-windows-setup.exe",
        "install.sh",
        "",
    ] {
        assert_eq!(parse_name(name), None, "{name}");
    }
}

#[test]
fn newest_is_per_variant_and_numeric() {
    let json = r#"{"files":[
        {"name":"pled-harness-1.9.0-x86_64-linux-v4","size":10,"sha256":"aa"},
        {"name":"pled-harness-1.10.0-x86_64-linux-v4","size":11,"sha256":null},
        {"name":"pled-harness-1.10.0-x86_64-linux-v4.sha256","size":90},
        {"name":"pled-harness-2.0.0-rc1-x86_64-linux-v4"},
        {"name":"pled-harness-1.2.0-x86_64-linux-v3","sha256":"ABCDEFabcdefABCDEFabcdefABCDEFabcdefABCDEFabcdefABCDEFabcdef0123"},
        {"name":"pled-harness-src-1.10.0.tar.gz"}
    ]}"#;
    let releases = parse(json).expect("parse");
    assert_eq!(releases.len(), 3);
    assert_eq!(
        newest(&releases, "v4").map(|r| r.version.as_str()),
        Some("1.10.0")
    );
    assert_eq!(newest(&releases, "v4").and_then(|r| r.size), Some(11));
    let v3 = newest(&releases, "v3").expect("v3");
    assert_eq!(v3.version, "1.2.0");
    // A well-formed sha256 is kept (lowercased); a malformed one is dropped.
    assert_eq!(v3.sha256.as_deref().map(str::len), Some(64));
    assert!(v3.sha256.as_deref().is_some_and(|h| h == h.to_lowercase()));
    assert_eq!(releases[0].sha256, None);
    assert!(newest(&releases, "musl").is_none());
}

#[test]
fn garbage_listings_are_errors_or_empty() {
    assert!(parse("not json").is_err());
    assert!(parse("\"text\"").is_err());
    assert_eq!(parse("{}").expect("empty").len(), 0);
    assert_eq!(parse(r#"{"files":[{"size":1}]}"#).ok(), None);
}

#[tokio::test]
async fn fetch_listing_reads_the_server_and_reports_http_errors() {
    use crate::testing::{Server, client};
    let json =
        br#"{"files":[{"name":"pled-harness-1.5.0-x86_64-linux-v3","size":1,"sha256":null}]}"#;
    let server = Server::start([("/downloads.json".to_string(), json.to_vec())].into()).await;
    let releases = super::fetch_listing(&client(), &server.base)
        .await
        .expect("listing");
    assert_eq!(releases.len(), 1);
    // A trailing slash on the base does not double up.
    let with_slash = format!("{}/", server.base);
    assert!(super::fetch_listing(&client(), &with_slash).await.is_ok());
    assert_eq!(server.hits("/downloads.json"), 2, "both bases hit one path");

    let empty = Server::start(Default::default()).await;
    let err = super::fetch_listing(&client(), &empty.base)
        .await
        .expect_err("404");
    assert!(matches!(err, super::UpdateError::Status(404)));
}

#[tokio::test]
async fn the_release_client_introduces_itself_as_the_product() {
    use crate::testing::Server;
    let server = Server::start(Default::default()).await;
    let client = crate::http_client(Some("none")).expect("client");
    let _ = client.get(&server.base).send().await.expect("request");
    let agents = server.agents.lock().expect("agents");
    assert_eq!(*agents, [pled_harness_types::user_agent()]);
    assert!(agents[0].starts_with("Pled-Harness/"), "{}", agents[0]);
}

#[test]
fn the_windows_installer_is_never_an_update_candidate() {
    let json = r#"{"files":[
        {"name":"pled-harness-1.2.0-x86_64-windows-v3.exe","size":3},
        {"name":"pled-harness-9.0.0-x86_64-windows-setup.exe","size":3},
        {"name":"pled-harness-9.0.0-x86_64-windows-setup.exe.sha256","size":3}
    ]}"#;
    let releases = parse(json).expect("parse");
    assert_eq!(releases.len(), 1);
    for variant in ["windows-v3", "windows-v2", "windows-setup", "setup", "dev"] {
        assert!(
            newest(&releases, variant).is_none_or(|r| r.version == "1.2.0"),
            "{variant}"
        );
    }
}

#[tokio::test]
async fn read_capped_enforces_byte_cap_and_read_deadline() {
    use std::time::{Duration, Instant};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn serve_once(
        raw: Vec<u8>,
        stall: bool,
    ) -> (reqwest::Response, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let task = tokio::spawn(async move {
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
            let _ = socket.write_all(&raw).await;
            let _ = socket.flush().await;
            if stall {
                tokio::time::sleep(Duration::from_secs(30)).await;
            } else {
                let _ = socket.shutdown().await;
            }
        });
        let response = crate::testing::client()
            .get(format!("http://{addr}/downloads.json"))
            .send()
            .await
            .expect("response");
        (response, task)
    }

    let oversized = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n\
                      6\r\n123456\r\n6\r\n789012\r\n0\r\n\r\n"
        .to_vec();
    let (mut response, server) = serve_once(oversized, false).await;
    let err = super::listing::read_capped_with_timeout(&mut response, 10, Duration::from_secs(5))
        .await
        .expect_err("oversized body must fail");
    server.abort();
    assert!(
        matches!(&err, super::UpdateError::Listing(msg) if msg.contains("more than 10 bytes")),
        "expected Listing cap error, got {err:?}"
    );

    let stalled = b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n{\"files\":[".to_vec();
    let (mut response, server) = serve_once(stalled, true).await;
    let started = Instant::now();
    let err =
        super::listing::read_capped_with_timeout(&mut response, 1024, Duration::from_millis(100))
            .await
            .expect_err("stalled listing must time out");
    let elapsed = started.elapsed();
    server.abort();
    assert!(
        matches!(err, super::UpdateError::Timeout),
        "expected Timeout, got {err:?}"
    );
    assert!(elapsed < Duration::from_secs(2), "took {elapsed:?}");
}

#[test]
fn nightly_names_reject_plus_and_invalid_chars() {
    use pled_harness_types::UpdateChannel;
    assert_eq!(
        super::listing::parse_name_for_channel(
            "pled-harness-1.3.1-nightly.20261229-x86_64-linux-v3.tar.gz",
            UpdateChannel::Nightly
        ),
        Some(("1.3.1-nightly.20261229".into(), "v3".into()))
    );
    assert_eq!(
        super::listing::parse_name_for_channel(
            "pled-harness-1.3.1-nightly.20261229+deadbeef-x86_64-linux-v3.tar.gz",
            UpdateChannel::Nightly
        ),
        None
    );
    assert_eq!(
        super::listing::parse_name_for_channel(
            "pled-harness-1.3.1-nightly.20261229%20x-x86_64-linux-v3.tar.gz",
            UpdateChannel::Nightly
        ),
        None
    );
    assert_eq!(
        super::listing::parse_name_for_channel(
            "pled-harness-1.3.1-x86_64-linux-v3.tar.gz",
            UpdateChannel::Nightly
        ),
        None
    );
    assert_eq!(
        super::listing::parse_name_for_channel(
            "pled-harness-1.3.1-nightly.20261229-x86_64-linux-v3.tar.gz",
            UpdateChannel::Stable
        ),
        None
    );
}
