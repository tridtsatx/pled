use super::*;

fn write(dir: &std::path::Path, body: &str) -> PathBuf {
    let path = dir.join("credentials.toml");
    std::fs::write(&path, body).expect("write fixture");
    path
}

#[test]
fn missing_file_is_not_an_error() {
    let dir = std::env::temp_dir().join(format!("pled-import-{}", std::process::id()));
    let path = dir.join("absent.toml");
    assert_eq!(
        devin_account_from(&path, "devin-1").expect("absent file is fine"),
        None
    );
}

#[test]
fn reads_key_and_urls() {
    let dir = tempdir("ok");
    let path = write(
        &dir,
        r#"
windsurf_api_key = "  devin-session-token$abc.def.ghi  "
api_server_url = "https://server.codeium.com"
devin_webapp_host = "app.devin.ai"
devin_api_url = "https://api.devin.ai"
"#,
    );
    let account = devin_account_from(&path, "devin-1")
        .expect("parses")
        .expect("some account");
    assert_eq!(account.label, "devin-1");
    assert_eq!(account.kind, "oauth");
    assert_eq!(account.access, "devin-session-token$abc.def.ghi");
    assert_eq!(
        account.extra.get("api_server_url").and_then(|v| v.as_str()),
        Some("https://server.codeium.com")
    );
    assert_eq!(
        account.extra.get("session_token").and_then(|v| v.as_str()),
        Some("devin-session-token$abc.def.ghi")
    );
    assert!(account.extra.contains_key("imported_from"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn accepts_enterprise_windsurf_host_and_optional_api_server_url() {
    let dir = tempdir("enterprise");
    let path = write(
        &dir,
        r#"
windsurf_api_key = "sk-enterprise-key"
api_server_url = "https://server.enterprise.windsurf.com"
"#,
    );
    let account = devin_account_from(&path, "devin-1")
        .expect("enterprise host parses")
        .expect("some account");
    assert_eq!(account.access, "sk-enterprise-key");
    assert_eq!(
        account.extra.get("api_server_url").and_then(|v| v.as_str()),
        Some("https://server.enterprise.windsurf.com")
    );

    let default_path = write(
        &dir,
        r#"
windsurf_api_key = "sk-default-server-key"
"#,
    );
    let account_default = devin_account_from(&default_path, "devin-1")
        .expect("omitted api_server_url parses")
        .expect("some account");
    assert_eq!(
        account_default
            .extra
            .get("api_server_url")
            .and_then(|v| v.as_str()),
        Some("https://server.codeium.com")
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn missing_or_empty_key_is_refused() {
    let dir = tempdir("empty");
    let empty_path = write(&dir, "windsurf_api_key = \"   \"\n");
    let err = devin_account_from(&empty_path, "devin-1").expect_err("empty key must fail");
    assert!(matches!(err, AuthError::Denied(_)), "got {err:?}");

    let missing_path = write(&dir, "api_server_url = \"https://server.codeium.com\"\n");
    let missing_err =
        devin_account_from(&missing_path, "devin-1").expect_err("missing key must fail");
    assert!(
        matches!(missing_err, AuthError::Denied(_)),
        "got {missing_err:?}"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn unsupported_host_or_invalid_url_is_refused() {
    let dir = tempdir("bad-host");
    let path = write(
        &dir,
        r#"
windsurf_api_key = "sk-valid-key"
api_server_url = "https://evil.example.com"
"#,
    );
    let err = devin_account_from(&path, "devin-1").expect_err("unsupported host must fail");
    assert!(matches!(err, AuthError::Store(_)), "got {err:?}");
    let msg = format!("{err}");
    assert!(msg.contains("evil.example.com"), "got {msg}");

    let bad_url_path = write(
        &dir,
        r#"
windsurf_api_key = "sk-valid-key"
api_server_url = "not a url"
"#,
    );
    let bad_err = devin_account_from(&bad_url_path, "devin-1").expect_err("invalid url must fail");
    assert!(matches!(bad_err, AuthError::Store(_)), "got {bad_err:?}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn unparseable_file_is_refused() {
    let dir = tempdir("bad");
    let path = write(&dir, "this is not toml = = =");
    let err = devin_account_from(&path, "devin-1").expect_err("garbage must fail");
    assert!(matches!(err, AuthError::Store(_)), "got {err:?}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn candidate_paths_include_xdg_home_and_platform_locations() {
    let home = PathBuf::from("/home/alice");
    let linux = devin_credentials_candidates_from(
        Some(OsStr::new("/xdg/data")),
        Some(&home),
        None,
        false,
        false,
    );
    assert_eq!(
        linux,
        vec![
            PathBuf::from("/xdg/data/devin/credentials.toml"),
            PathBuf::from("/home/alice/.local/share/devin/credentials.toml"),
        ]
    );

    // Deduplicates when XDG_DATA_HOME points to ~/.local/share
    let dedup = devin_credentials_candidates_from(
        Some(OsStr::new("/home/alice/.local/share")),
        Some(&home),
        None,
        false,
        false,
    );
    assert_eq!(
        dedup,
        vec![PathBuf::from(
            "/home/alice/.local/share/devin/credentials.toml"
        )]
    );

    let macos = devin_credentials_candidates_from(None, Some(&home), None, true, false);
    assert_eq!(
        macos,
        vec![
            PathBuf::from("/home/alice/.local/share/devin/credentials.toml"),
            PathBuf::from("/home/alice/Library/Application Support/devin/credentials.toml"),
        ]
    );

    let windows = devin_credentials_candidates_from(
        None,
        Some(&home),
        Some(OsStr::new("C:\\Users\\alice\\AppData\\Roaming")),
        false,
        true,
    );
    assert_eq!(
        windows,
        vec![
            PathBuf::from("/home/alice/.local/share/devin/credentials.toml"),
            PathBuf::from("C:\\Users\\alice\\AppData\\Roaming").join("devin/credentials.toml"),
        ]
    );
}

#[test]
fn devin_cli_account_error_lists_probed_paths_when_missing() {
    let dir = tempdir("missing-cli");
    // Only run the direct missing-path formatting check if real machine has no devin creds.
    if devin_account("devin-1").is_ok_and(|opt| opt.is_none()) {
        let err = devin_cli_account("devin-1").expect_err("missing devin cli creds must fail");
        let msg = format!("{err}");
        assert!(msg.contains("No Devin CLI credentials found (probed:"));
        assert!(msg.contains("Run `devin auth login`, then retry."));
    }
    std::fs::remove_dir_all(&dir).ok();
}

fn tempdir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "pled-import-{}-{tag}-{:?}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}
