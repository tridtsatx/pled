use std::fs;
use std::path::{Path, PathBuf};

use pled_harness_relay::testing::TestRelay;
use pled_harness_update::{CURRENT_VERSION, fetch_listing, http_client, install, newest};

use super::{checked, command, pled_exe, serve, stop};

fn powershell(root: &Path, script: &str) -> std::process::Command {
    let exe = PathBuf::from(std::env::var_os("SystemRoot").unwrap())
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let mut cmd = command(&exe, root);
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script]);
    cmd
}

// Publish only the baseline build, under the exact name understood by both installers.
async fn publish(root: &Path) -> (TestRelay, String) {
    let downloads = root.join("downloads");
    fs::create_dir(&downloads).unwrap();
    let asset = downloads.join(format!(
        "pled-harness-{CURRENT_VERSION}-x86_64-windows-v2.exe"
    ));
    let source = pled_exe();
    if fs::hard_link(&source, &asset).is_err() {
        fs::copy(source, &asset).unwrap();
    }
    let mut hash = powershell(
        root,
        r#"
        $ErrorActionPreference = 'Stop'
        (Get-FileHash -LiteralPath $env:ASSET -Algorithm SHA256).Hash |
            Set-Content -Encoding ASCII -LiteralPath "$env:ASSET.sha256"
    "#,
    );
    hash.env("ASSET", asset);
    checked(hash, &[]).await;
    let relay = TestRelay::start_with(|cfg| cfg.downloads_dir = Some(downloads))
        .await
        .unwrap();
    let base = relay
        .url()
        .trim_end_matches("/v1/relay")
        .replacen("ws:", "http:", 1);
    (relay, base)
}

#[test]
#[ignore = "temporarily registers the download in HKCU; use a disposable profile"]
fn powershell_installs_from_the_served_script_and_v2_only_listing() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let _guard = super::registration::guard(root);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (_relay, base) = rt.block_on(publish(root));
    let dir = root.join("bin");
    let mut install = powershell(
        root,
        r#"
        $ErrorActionPreference = 'Stop'
        [Net.WebRequest]::DefaultWebProxy = $null
        Invoke-RestMethod -UseBasicParsing "$env:PLED_INSTALL_BASE/install.ps1" | Invoke-Expression
        $installed = Join-Path $env:PLED_INSTALL_DIR 'pled.exe'
        if ((Get-FileHash -LiteralPath $installed).Hash -ne (Get-FileHash -LiteralPath $env:SOURCE).Hash) {
            throw 'not the published executable'
        }
    "#,
    );
    install
        .env("PLED_INSTALL_BASE", base)
        .env("PLED_INSTALL_DIR", &dir)
        .env("SOURCE", pled_exe());
    rt.block_on(checked(install, &[]));
    let exe = dir.join("pled.exe");
    rt.block_on(checked(
        command(&exe, root),
        &["windows-integration", "uninstall"],
    ));
    super::registration::wait_removed(&exe);
}

#[tokio::test]
async fn update_keeps_the_running_daemon_and_reclaims_its_old_image_on_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let (_relay, base) = publish(root).await;
    let client = http_client(Some("none")).unwrap();
    let releases = fetch_listing(&client, &base).await.unwrap();
    let release = newest(&releases, "windows-v2").unwrap();
    assert!(release.sha256.is_some());
    let exe = root.join("pled.exe");
    let old = root.join("pled.exe.old");
    fs::copy(pled_exe(), &exe).unwrap();
    let daemon = serve(root, command(&exe, root)).await;
    let socket = pled_harness_config::Paths::under(&root.join("home")).socket_path();
    // Same version deliberately: exercise the real verified swap, not the CLI's newer-only gate.
    install(&client, &base, release, &exe).await.unwrap();
    let status = pled_harness_client::daemon_status(&socket, CURRENT_VERSION)
        .await
        .unwrap();
    assert_eq!(Some(status.pid), daemon.id());
    assert!(old.is_file());
    assert!(
        fs::OpenOptions::new().write(true).open(&old).is_err(),
        "old image is not locked"
    );
    checked(command(&exe, root), &["daemon", "status"]).await;
    stop(root, daemon).await;
    // --version exits inside clap, before the startup cleanup runs.
    checked(command(&exe, root), &["i18n", "list"]).await;
    assert!(!old.try_exists().unwrap());
}
