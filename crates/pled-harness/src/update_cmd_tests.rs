use pled_harness_types::{Config, UpdateSource};

use super::*;

#[test]
fn manual_update_instructions_never_mix_installers_and_managers() {
    for (source, expected) in [
        (UpdateSource::Managed("winget".into()), "winget"),
        (UpdateSource::Managed("Pled Setup".into()), "Pled Setup"),
        (UpdateSource::PackageManager, "package manager"),
        (
            UpdateSource::PowerShell,
            "irm https://pled.sh/install.ps1 | iex",
        ),
    ] {
        let hint = install_hint(&source);
        assert!(hint.contains(expected), "{hint}");
        assert!(!hint.contains("curl"), "{hint}");
        if source != UpdateSource::PowerShell {
            assert!(!hint.contains("pled.sh"), "{hint}");
        }
    }
}

#[test]
fn an_unpublished_variant_says_so() {
    assert_eq!(variant_of(Some(UpdateVariant::V4)), "v4");
    // The test binary is not a release build.
    assert_eq!(variant_of(None), "dev");
}

/// A listing server answering one fixed document.
async fn listing_server(json: &'static str) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let _ = socket.read(&mut buf).await;
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
                    json.len()
                );
                let _ = socket.write_all(reply.as_bytes()).await;
            });
        }
    });
    base
}

fn config_for(base: String) -> Config {
    let mut config = Config::default();
    config.update.base_url = base;
    // 127.0.0.1 must not go through an environment proxy.
    config.provider.proxy = Some("none".into());
    config
}

#[tokio::test]
async fn check_prints_both_versions_and_does_not_install() {
    let base = listing_server(
        r#"{"files":[{"name":"pled-harness-99.0.0-x86_64-linux-v3","size":1,"sha256":null}]}"#,
    )
    .await;
    let mut out = Vec::new();
    let paths = pled_harness_config::Paths::under(std::path::Path::new("/tmp/pled-test-update"));
    update(
        true,
        Some(UpdateVariant::V3),
        None,
        &paths,
        &config_for(base),
        &mut out,
    )
    .await
    .unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("current: "), "{text}");
    assert!(text.contains("latest:  99.0.0"), "{text}");
    assert!(text.contains("update available"), "{text}");
}

#[tokio::test]
async fn a_variant_nobody_published_is_not_an_error() {
    let base = listing_server(r#"{"files":[]}"#).await;
    let mut out = Vec::new();
    let paths = pled_harness_config::Paths::under(std::path::Path::new("/tmp/pled-test-update"));
    update(true, None, None, &paths, &config_for(base), &mut out)
        .await
        .unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("no dev release"), "{text}");
    assert!(text.contains("--variant"), "{text}");
}

#[tokio::test]
async fn the_current_version_is_up_to_date() {
    let name = format!(
        "pled-harness-{}-x86_64-linux-v3",
        pled_harness_update::CURRENT_VERSION
    );
    let json: &'static str =
        Box::leak(format!(r#"{{"files":[{{"name":"{name}"}}]}}"#).into_boxed_str());
    let base = listing_server(json).await;
    let mut out = Vec::new();
    let paths = pled_harness_config::Paths::under(std::path::Path::new("/tmp/pled-test-update"));
    update(
        false,
        Some(UpdateVariant::V3),
        None,
        &paths,
        &config_for(base),
        &mut out,
    )
    .await
    .unwrap();
    assert!(String::from_utf8(out).unwrap().contains("up to date"));
}
