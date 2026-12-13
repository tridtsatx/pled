use super::*;

#[test]
fn detects_paths_and_https_urls_and_refuses_the_rest() {
    assert!(matches!(
        Source::detect("https://gist.githubusercontent.com/u/1/raw/pled-setup.toml"),
        Ok(Source::Url(url)) if url.host_str() == Some("gist.githubusercontent.com")
    ));
    assert!(matches!(
        Source::detect("HTTPS://example.com/s.toml"),
        Ok(Source::Url(_))
    ));
    assert!(matches!(
        Source::detect("http://example.com/s.toml"),
        Err(SetupError::InsecureUrl(_))
    ));
    assert!(matches!(
        Source::detect("ftp://example.com/s.toml"),
        Err(SetupError::UnsupportedScheme(scheme)) if scheme == "ftp"
    ));
    assert!(matches!(
        Source::detect("https://"),
        Err(SetupError::Download(_))
    ));
    for path in [
        "pled-setup.toml",
        "./dir/x.toml",
        "/tmp/a b.toml",
        "C:\\x.toml",
    ] {
        assert_eq!(
            Source::detect(path).unwrap(),
            Source::Path(PathBuf::from(path)),
            "{path}"
        );
    }
}

#[test]
fn reads_a_local_file_within_the_cap() {
    let dir = tempfile::tempdir().unwrap();
    let ok = dir.path().join("ok.toml");
    std::fs::write(&ok, "version = 1\n").unwrap();
    assert_eq!(read_path(&ok).unwrap(), "version = 1\n");

    let big = dir.path().join("big.toml");
    std::fs::write(&big, vec![b'#'; MAX_BUNDLE_BYTES + 1]).unwrap();
    assert!(matches!(read_path(&big), Err(SetupError::TooLarge { .. })));

    let binary = dir.path().join("bin");
    std::fs::write(&binary, [0xff, 0xfe, 0x00]).unwrap();
    assert!(matches!(read_path(&binary), Err(SetupError::NotUtf8)));

    assert!(matches!(
        read_path(&dir.path().join("missing")),
        Err(SetupError::Read { .. })
    ));
}

fn response(status: u16, body: impl Into<reqwest::Body>) -> reqwest::Response {
    reqwest::Response::from(
        http::Response::builder()
            .status(status)
            .body(body.into())
            .unwrap(),
    )
}

#[tokio::test]
async fn a_download_is_capped_checked_and_not_html() {
    assert_eq!(
        read_body(response(200, "version = 1\n")).await.unwrap(),
        "version = 1\n"
    );
    assert!(matches!(
        read_body(response(200, vec![b'#'; MAX_BUNDLE_BYTES + 1])).await,
        Err(SetupError::TooLarge { .. })
    ));
    assert!(matches!(
        read_body(response(200, "  <!DOCTYPE html><html>gist page</html>")).await,
        Err(SetupError::Html)
    ));
    assert!(matches!(
        read_body(response(404, "not found")).await,
        Err(SetupError::Download(message)) if message.contains("404")
    ));
}

#[tokio::test]
async fn fetch_refuses_plain_http() {
    let url = Url::parse("http://example.com/s.toml").unwrap();
    assert!(matches!(
        fetch(&url, None).await,
        Err(SetupError::InsecureUrl(_))
    ));
}
