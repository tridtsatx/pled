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
