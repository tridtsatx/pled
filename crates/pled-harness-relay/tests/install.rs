#![cfg(unix)]

//! `install.sh` served by the relay, run by a real `sh` against it. Linux hosts only: the
//! script is run here as on Linux, or as on macOS with stand-ins for the macOS tools. Every run gets temp dirs
//! for the install dir, HOME and all XDG dirs: nothing here touches the real ones. The macOS
//! path is tested in `install/macos.rs` with stand-ins for the macOS tools.

#![cfg(target_os = "linux")]

use std::ffi::OsString;
use std::fs;
use std::net::SocketAddr;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::process::{Command, Output};

use pled_harness_relay::config::Config;
use tokio::net::TcpListener;
use tokio::sync::oneshot;

#[path = "install/macos.rs"]
mod macos;

fn on_path(tool: &str) -> bool {
    Command::new("sh")
        .args(["-c", &format!("command -v {tool}")])
        .output()
        .is_ok_and(|o| o.status.success())
}

fn sha256_hex(path: &Path) -> String {
    let sum = Command::new("sha256sum").arg(path).output().unwrap();
    let hex = String::from_utf8(sum.stdout).unwrap();
    hex.split_whitespace().next().unwrap().to_owned()
}

/// Publishes `name` with `body` and its `.sha256` in `dir`.
fn publish(dir: &Path, name: &str, body: &[u8]) {
    fs::write(dir.join(name), body).unwrap();
    fs::write(
        dir.join(format!("{name}.sha256")),
        format!("{}  {name}\n", sha256_hex(&dir.join(name))),
    )
    .unwrap();
}

// Both hidden subcommand names are present in the compiled Harness, unlike the IDE CLI.
const HARNESS: &str = "#!/bin/sh\n# mcp-bridge open-url\n";

fn fake_build(dir: &Path, version: &str) {
    let body = format!("{HARNESS}echo 'pled {version}'\n");
    publish(
        dir,
        &format!("pled-harness-{version}-x86_64-linux-v3"),
        body.as_bytes(),
    );
}

/// A pled that prints its version like the real one and leaves `pled.stopped` next to itself
/// when asked to `daemon stop --force`.
fn fake_installed(dir: &Path, version: &str) {
    let body = format!(
        "{HARNESS}case \"$1\" in\n  --version) echo 'pled {version} (abc1234)' ;;\n  daemon) echo \"$*\" > \"$0.stopped\" ;;\nesac\n"
    );
    let bin = dir.join("pled");
    fs::write(&bin, body).unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
}

/// One run of the served script against a relay that publishes `downloads`.
struct Run<'a> {
    downloads: &'a Path,
    install: &'a Path,
    /// HOME and the parent of every XDG dir (`config`, `data`, `state`, `cache`, `run`).
    home: &'a Path,
    args: &'a str,
    /// The app-launcher entry goes to `<home>/data` when true; none otherwise.
    desktop: bool,
    /// Put in front of PATH.
    path_prefix: Option<&'a Path>,
    env: Vec<(&'a str, &'a str)>,
    /// No controlling terminal: /dev/tty cannot be opened, as in a cron job or a CI step.
    detached: bool,
}

impl<'a> Run<'a> {
    fn new(downloads: &'a Path, install: &'a Path, home: &'a Path) -> Self {
        Run {
            downloads,
            install,
            home,
            args: "",
            desktop: false,
            path_prefix: None,
            env: Vec::new(),
            detached: true,
        }
    }

    async fn go(self) -> Output {
        let mut cfg = Config {
            bind: SocketAddr::from(([127, 0, 0, 1], 0)),
            ..Config::default()
        };
        cfg.downloads_dir = Some(self.downloads.to_path_buf());
        let listener = TcpListener::bind(cfg.bind).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (stop, rx) = oneshot::channel::<()>();
        let server = tokio::spawn(pled_harness_relay::serve(listener, cfg, async {
            let _ = rx.await;
        }));
        let mut cmd = self.command(addr);
        let out = tokio::task::spawn_blocking(move || cmd.output().unwrap())
            .await
            .unwrap();
        let _ = stop.send(());
        let _ = server.await;
        out
    }

    fn command(self, addr: SocketAddr) -> Command {
        let fetch = if on_path("curl") {
            "curl -fsS"
        } else {
            "wget -qO-"
        };
        let script = format!(
            "{fetch} \"$PLED_INSTALL_BASE/install.sh\" | sh -s -- {}",
            self.args
        );
        let mut cmd = if self.detached && on_path("setsid") {
            let mut c = Command::new("setsid");
            c.arg("sh");
            c
        } else {
            Command::new("sh")
        };
        cmd.arg("-c").arg(script);
        let xdg = |name: &str| self.home.join(name);
        cmd.env("PLED_DESKTOP", if self.desktop { "1" } else { "0" })
            .env("PLED_INSTALL_BASE", format!("http://{addr}"))
            .env("PLED_VARIANT", "v3")
            .env("PLED_INSTALL_DIR", self.install)
            .env("HOME", self.home)
            .env("XDG_CONFIG_HOME", xdg("config"))
            .env("XDG_DATA_HOME", xdg("data"))
            .env("XDG_STATE_HOME", xdg("state"))
            .env("XDG_CACHE_HOME", xdg("cache"))
            .env("XDG_RUNTIME_DIR", xdg("run"))
            .env_remove("PLED_VERSION")
            .env_remove("PAGER");
        let mut path = OsString::new();
        if let Some(prefix) = self.path_prefix {
            path.push(prefix);
            path.push(":");
        }
        // Never let xdg-mime contact a running desktop session.
        let mime = self.home.join("xdg-mime");
        if !mime.exists() {
            fs::write(
                &mime,
                r#"#!/bin/sh
case "$1" in
    query) if [ -f "$HOME/default" ]; then cat "$HOME/default"; fi ;;
    default) echo "$2" > "$HOME/default"
             mkdir -p "$XDG_CONFIG_HOME"
             printf '[Default Applications]\n%s=%s;\n' "$3" "$2" > "$XDG_CONFIG_HOME/mimeapps.list" ;;
esac
"#,
            )
            .unwrap();
            fs::set_permissions(mime, fs::Permissions::from_mode(0o755)).unwrap();
        }
        path.push(self.home);
        path.push(":");
        path.push(std::env::var_os("PATH").unwrap_or_default());
        cmd.env("PATH", path);
        for (k, v) in self.env {
            cmd.env(k, v);
        }
        cmd
    }
}

fn log(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn tools_present() -> bool {
    if !(on_path("curl") || on_path("wget")) || !on_path("sha256sum") {
        eprintln!("skipped: needs curl or wget, and sha256sum");
        return false;
    }
    true
}

fn dirs() -> (tempfile::TempDir, tempfile::TempDir, tempfile::TempDir) {
    (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    )
}

fn version_of(bin: &Path) -> String {
    let run = Command::new(bin).arg("--version").output().unwrap();
    String::from_utf8_lossy(&run.stdout).trim().to_owned()
}

#[tokio::test]
async fn installs_the_newest_build_after_checking_it() {
    if !tools_present() {
        return;
    }
    let (dl, target, home) = dirs();
    // 1.1.0 must beat 1.0.9 and 1.0.10 (numeric, not lexical, order).
    for v in ["1.0.9", "1.1.0", "1.0.10"] {
        fake_build(dl.path(), v);
    }
    let out = Run::new(dl.path(), target.path(), home.path()).go().await;
    assert!(out.status.success(), "{}", log(&out));
    let bin = target.path().join("pled");
    let mode = fs::metadata(&bin).unwrap().permissions().mode();
    assert_eq!(mode & 0o755, 0o755, "{mode:o}");
    assert_eq!(version_of(&bin), "pled 1.1.0");
    // The short name is a link to the binary; no temp file is left behind.
    let link = target.path().join("pled-harness");
    assert_eq!(fs::read_link(&link).unwrap(), Path::new("pled"));
    let leftovers = fs::read_dir(target.path()).unwrap().count();
    assert_eq!(leftovers, 2, "temp file left behind");
}

#[tokio::test]
async fn refuses_a_build_whose_sha256_does_not_match() {
    if !tools_present() {
        return;
    }
    let (dl, target, home) = dirs();
    fake_build(dl.path(), "1.1.0");
    let sha = dl.path().join("pled-harness-1.1.0-x86_64-linux-v3.sha256");
    fs::write(&sha, format!("{}  pled\n", "0".repeat(64))).unwrap();
    let out = Run::new(dl.path(), target.path(), home.path()).go().await;
    assert!(!out.status.success(), "{}", log(&out));
    assert!(log(&out).contains("sha256 mismatch"), "{}", log(&out));
    assert_eq!(
        fs::read_dir(target.path()).unwrap().count(),
        0,
        "{}",
        log(&out)
    );
}

#[tokio::test]
async fn adds_an_app_launcher_entry_for_the_installed_binary() {
    if !tools_present() {
        return;
    }
    let (dl, target, home) = dirs();
    fake_build(dl.path(), "1.1.0");
    let mut run = Run::new(dl.path(), target.path(), home.path());
    run.desktop = true;
    let out = run.go().await;
    assert!(out.status.success(), "{}", log(&out));
    let data = home.path().join("data");
    let entry = fs::read_to_string(data.join("applications/pled.desktop")).unwrap();
    let bin = target.path().join("pled");
    assert!(entry.starts_with("[Desktop Entry]\n"), "{entry}");
    for line in [
        "Name=Pled Harness",
        "GenericName=Coding agent",
        "Comment=Pled your case, not your wallet",
        "Terminal=false",
    ] {
        assert!(entry.lines().any(|l| l == line), "{line} missing:\n{entry}");
    }
    assert!(
        entry.contains(&format!("Exec=\"{}\"\n", bin.display())),
        "{entry}"
    );
    let icon = data.join("icons/hicolor/scalable/apps/pled.svg");
    assert!(
        entry.contains(&format!("Icon={}\n", icon.display())),
        "{entry}"
    );
    let svg = fs::read_to_string(icon).unwrap();
    assert!(svg.starts_with("<svg") && svg.contains("#D6DCAA"), "{svg}");

    // The hidden entry that makes `pled://` links run `pled open-url`.
    let handler = fs::read_to_string(data.join("applications/pled-url-handler.desktop")).unwrap();
    for line in [
        "NoDisplay=true",
        "MimeType=x-scheme-handler/pled;",
        "Terminal=false",
    ] {
        assert!(
            handler.lines().any(|l| l == line),
            "{line} missing:\n{handler}"
        );
    }
    assert!(
        handler.contains(&format!("Exec=\"{}\" open-url %u\n", bin.display())),
        "{handler}"
    );
}

#[tokio::test]
async fn update_installs_a_newer_build_over_the_installed_one() {
    if !tools_present() {
        return;
    }
    let (dl, target, home) = dirs();
    fake_installed(target.path(), "1.0.9");
    fake_build(dl.path(), "1.0.10");
    let mut run = Run::new(dl.path(), target.path(), home.path());
    run.args = "update";
    let out = run.go().await;
    assert!(out.status.success(), "{}", log(&out));
    assert_eq!(version_of(&target.path().join("pled")), "pled 1.0.10");
}

#[tokio::test]
async fn update_leaves_an_up_to_date_install_alone() {
    if !tools_present() {
        return;
    }
    let (dl, target, home) = dirs();
    fake_installed(target.path(), "1.1.0");
    let before = fs::read(target.path().join("pled")).unwrap();
    fake_build(dl.path(), "1.1.0");
    fake_build(dl.path(), "1.0.9");
    let mut run = Run::new(dl.path(), target.path(), home.path());
    run.args = "update";
    let out = run.go().await;
    assert!(out.status.success(), "{}", log(&out));
    assert!(
        log(&out).contains("pled 1.1.0 is up to date"),
        "{}",
        log(&out)
    );
    assert_eq!(fs::read(target.path().join("pled")).unwrap(), before);
    assert!(!target.path().join("pled-harness").exists());
}

#[tokio::test]
async fn update_says_so_when_pled_is_not_installed() {
    if !tools_present() {
        return;
    }
    let (dl, target, home) = dirs();
    fake_build(dl.path(), "1.1.0");
    let mut run = Run::new(dl.path(), target.path(), home.path());
    run.args = "update";
    let out = run.go().await;
    assert!(!out.status.success(), "{}", log(&out));
    assert!(log(&out).contains("not installed"), "{}", log(&out));
    assert_eq!(fs::read_dir(target.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn uninstall_removes_the_binary_link_launcher_entry_and_icons() {
    if !tools_present() {
        return;
    }
    let (dl, target, home) = dirs();
    fake_build(dl.path(), "1.1.0");
    let mut run = Run::new(dl.path(), target.path(), home.path());
    run.desktop = true;
    let out = run.go().await;
    assert!(out.status.success(), "{}", log(&out));
    // A file that is not ours next to the link.
    let icons = home.path().join("data/icons/hicolor/scalable/apps");
    fs::write(target.path().join("other"), "keep").unwrap();
    let mime = home.path().join("config/mimeapps.list");
    assert!(
        fs::read_to_string(&mime)
            .unwrap()
            .contains("pled-url-handler.desktop")
    );
    fs::write(&mime, "[Default Applications]\nx-scheme-handler/pled=ide.desktop;\n[Added Associations]\nx-scheme-handler/pled=ide.desktop;pled-url-handler.desktop;other.desktop;\ntext/plain=ide.desktop;\n").unwrap();
    let mut run = Run::new(dl.path(), target.path(), home.path());
    run.args = "delete";
    let out = run.go().await;
    assert!(out.status.success(), "{}", log(&out));
    let data = home.path().join("data");
    for gone in [
        target.path().join("pled"),
        target.path().join("pled-harness"),
        data.join("applications/pled.desktop"),
        data.join("applications/pled-url-handler.desktop"),
        icons.join("pled.svg"),
    ] {
        assert!(
            fs::symlink_metadata(&gone).is_err(),
            "{} is still there",
            gone.display()
        );
    }
    assert!(target.path().join("other").exists());
    assert_eq!(
        fs::read_to_string(mime).unwrap(),
        "[Default Applications]\nx-scheme-handler/pled=ide.desktop;\n[Added Associations]\nx-scheme-handler/pled=ide.desktop;other.desktop;\ntext/plain=ide.desktop;\n"
    );
    // A second uninstall finds nothing and says so.
    let mut again = Run::new(dl.path(), target.path(), home.path());
    again.args = "uninstall";
    let out = again.go().await;
    assert!(out.status.success(), "{}", log(&out));
    assert!(log(&out).contains("not installed"), "{}", log(&out));
}

#[tokio::test]
async fn uninstall_stops_the_daemon_and_keeps_user_data_without_purge() {
    if !tools_present() {
        return;
    }
    let (dl, target, home) = dirs();
    fake_installed(target.path(), "1.1.0");
    let config = home.path().join("config/pled");
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("config.toml"), "x = 1").unwrap();
    let mut run = Run::new(dl.path(), target.path(), home.path());
    run.args = "remove";
    let out = run.go().await;
    assert!(out.status.success(), "{}", log(&out));
    let stopped = fs::read_to_string(target.path().join("pled.stopped")).unwrap();
    assert_eq!(stopped.trim(), "daemon stop --force");
    assert!(!target.path().join("pled").exists());
    assert!(
        config.join("config.toml").exists(),
        "config deleted without --purge"
    );
}

#[tokio::test]
async fn purge_yes_removes_the_config_data_state_cache_and_runtime_dirs() {
    if !tools_present() {
        return;
    }
    let (dl, target, home) = dirs();
    fake_installed(target.path(), "1.1.0");
    let ours: Vec<_> = ["config", "data", "state", "cache", "run"]
        .iter()
        .map(|d| home.path().join(d).join("pled"))
        .collect();
    let theirs = home.path().join("config/other-app");
    for (d, name) in ours.iter().zip([
        "config.toml",
        "pled.db",
        "auth.json",
        "catalog.json",
        "daemon.pid",
    ]) {
        fs::create_dir_all(d).unwrap();
        fs::write(d.join(name), "x").unwrap();
    }
    fs::create_dir_all(&theirs).unwrap();
    fs::write(theirs.join("f"), "keep").unwrap();
    let mut run = Run::new(dl.path(), target.path(), home.path());
    run.args = "uninstall --purge --yes";
    let out = run.go().await;
    assert!(out.status.success(), "{}", log(&out));
    for d in &ours {
        assert!(!d.exists(), "{} survived --purge", d.display());
    }
    assert!(theirs.join("f").exists());
}

fn put(home: &Path, relative: &str, body: &str) {
    let path = home.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

#[tokio::test]
async fn repeated_purge_keeps_the_ide_and_unknown_files_in_every_shared_root() {
    if !tools_present() {
        return;
    }
    let (dl, target, home) = dirs();
    let ours = [
        "config/pled/config.toml",
        "config/pled/providers.toml",
        "config/pled/keybindings.toml",
        "config/pled/memory.db-wal",
        "config/pled/skills/test/SKILL.md",
        "data/pled/pled.db",
        "data/pled/pled.db-wal",
        "data/pled/pled.db-shm",
        "data/pled/images/example",
        "data/pled/antigravity/state",
        "state/pled/auth.json",
        "state/pled/daemon.log.1",
        "state/pled/client.log",
        "state/pled/acp.log",
        "state/pled/history.jsonl",
        "state/pled/tasks/1.out",
        "state/pled/tool-output/mcp/result",
        "state/pled/remote/host.key",
        "cache/pled/catalog.json",
        "cache/pled/mcp/server.json",
        "cache/pled/models.v1.json",
        "cache/pled/git-1234.v1.json",
        "run/pled/daemon.sock",
        "run/pled/daemon.pid",
    ];
    let theirs = [
        "config/pled/settings.json",
        "config/pled/keymap.json",
        "config/pled/themes/mine.json",
        "config/pled/keys",
        "config/pled/config.toml.notes",
        "data/pled/extensions/a",
        "data/pled/db/0-stable/db.sqlite",
        "data/pled/pled.db.notes",
        "data/pled/pled-stable.sock",
        "state/pled/logs/Pled.log",
        "state/pled/auth.json.backup",
        "cache/pled/unknown",
        "cache/pled/git-1234-backup.v1.json",
        "run/pled/pled-stable.sock",
        "run/pled/keys",
        "custom/config.toml",
    ];
    for name in ours.iter().chain(&theirs) {
        put(home.path(), name, "original");
    }
    for _ in 0..2 {
        let mut run = Run::new(dl.path(), target.path(), home.path());
        run.args = "uninstall --purge --yes";
        let custom = home.path().join("custom");
        run.env = vec![("PLED_HOME", custom.to_str().unwrap())];
        let out = run.go().await;
        assert!(out.status.success(), "{}", log(&out));
        for name in ours {
            assert!(!home.path().join(name).exists(), "{name}");
        }
        for name in theirs {
            assert_eq!(
                fs::read_to_string(home.path().join(name)).unwrap(),
                "original",
                "{name}"
            );
        }
    }
}

#[tokio::test]
async fn purge_never_follows_links_or_recurses_into_a_file_slot() {
    if !tools_present() {
        return;
    }
    let (dl, target, home) = dirs();
    put(home.path(), "other/pled.db", "original");
    put(home.path(), "state/pled/auth.json/keys", "original");
    fs::create_dir_all(home.path().join("data")).unwrap();
    for link in ["data/pled", "state/pled/tasks"] {
        symlink(home.path().join("other"), home.path().join(link)).unwrap();
    }
    let mut run = Run::new(dl.path(), target.path(), home.path());
    run.args = "uninstall --purge --yes";
    let out = run.go().await;
    assert!(out.status.success(), "{}", log(&out));
    for name in ["other/pled.db", "state/pled/auth.json/keys"] {
        assert_eq!(
            fs::read_to_string(home.path().join(name)).unwrap(),
            "original"
        );
    }
    for link in ["data/pled", "state/pled/tasks"] {
        assert!(home.path().join(link).is_symlink());
    }
}

#[tokio::test]
async fn a_foreign_pled_is_never_run_replaced_or_unlinked() {
    if !tools_present() {
        return;
    }
    for linked in [false, true] {
        let (dl, target, home) = dirs();
        fake_build(dl.path(), "1.1.0");
        let bin = target.path().join("pled");
        let ide = if linked {
            target.path().join("editor")
        } else {
            bin.clone()
        };
        let body = "#!/bin/sh\necho called > \"$HOME/called\"\necho 'pled 1.0.0'\n";
        fs::write(&ide, body).unwrap();
        fs::set_permissions(&ide, fs::Permissions::from_mode(0o755)).unwrap();
        if linked {
            symlink(&ide, &bin).unwrap();
        }
        symlink("pled", target.path().join("pled-harness")).unwrap();
        for args in [
            "install --yes",
            "update",
            "uninstall",
            "uninstall --purge --yes",
        ] {
            let mut run = Run::new(dl.path(), target.path(), home.path());
            run.args = args;
            let out = run.go().await;
            assert_eq!(
                out.status.success(),
                args.starts_with("uninstall"),
                "{}",
                log(&out)
            );
            assert_eq!(fs::read_to_string(&bin).unwrap(), body);
            assert_eq!(bin.is_symlink(), linked);
            assert!(target.path().join("pled-harness").is_symlink());
            assert!(!home.path().join("called").exists());
        }
    }
}

#[tokio::test]
async fn desktop_files_and_links_taken_by_the_ide_survive_either_install_order() {
    if !tools_present() {
        return;
    }
    for ide_first in [true, false] {
        let (dl, target, home) = dirs();
        fake_build(dl.path(), "1.1.0");
        let install = || {
            let mut run = Run::new(dl.path(), target.path(), home.path());
            run.desktop = true;
            run
        };
        if !ide_first {
            assert!(install().go().await.status.success());
        }
        let files = [
            (
                "data/applications/pled.desktop",
                "[Desktop Entry]\nName=Pled\nExec=pled %F\n",
            ),
            (
                "data/applications/pled-url-handler.desktop",
                "[Desktop Entry]\nName=Pled Harness link handler\nExec=\"/ide/pled\" open-url %u\n",
            ),
            ("data/icons/hicolor/scalable/apps/pled.svg", "ide icon"),
            (
                "config/mimeapps.list",
                "[Default Applications]\nx-scheme-handler/pled=ide.desktop;\n",
            ),
            ("default", "ide.desktop\n"),
        ];
        for (name, body) in files {
            put(home.path(), name, body);
        }
        let link = target.path().join("pled-harness");
        if !ide_first {
            fs::remove_file(&link).unwrap();
        }
        symlink("editor", &link).unwrap();
        let out = install().go().await;
        assert!(out.status.success(), "{}", log(&out));
        assert!(target.path().join("pled").exists());
        let mut run = install();
        run.args = "uninstall";
        let out = run.go().await;
        assert!(out.status.success(), "{}", log(&out));
        assert!(!target.path().join("pled").exists());
        assert_eq!(fs::read_link(link).unwrap(), Path::new("editor"));
        for (name, body) in files {
            assert_eq!(fs::read_to_string(home.path().join(name)).unwrap(), body);
        }
    }
}

#[tokio::test]
async fn a_different_default_handler_is_not_displaced_or_removed() {
    if !tools_present() {
        return;
    }
    let (dl, target, home) = dirs();
    fake_build(dl.path(), "1.1.0");
    put(home.path(), "default", "ide.desktop\n");
    let mut run = Run::new(dl.path(), target.path(), home.path());
    run.desktop = true;
    let out = run.go().await;
    assert!(out.status.success(), "{}", log(&out));
    assert!(home.path().join("data/applications/pled.desktop").exists());
    assert!(
        !home
            .path()
            .join("data/applications/pled-url-handler.desktop")
            .exists()
    );
    assert_eq!(
        fs::read_to_string(home.path().join("default")).unwrap(),
        "ide.desktop\n"
    );
}

#[tokio::test]
async fn purge_without_yes_and_without_a_terminal_changes_nothing() {
    if !tools_present() {
        return;
    }
    let (dl, target, home) = dirs();
    fake_installed(target.path(), "1.1.0");
    let data = home.path().join("data/pled");
    fs::create_dir_all(&data).unwrap();
    let mut run = Run::new(dl.path(), target.path(), home.path());
    run.args = "uninstall --purge";
    let out = run.go().await;
    assert!(!out.status.success(), "{}", log(&out));
    assert!(log(&out).contains("--yes"), "{}", log(&out));
    assert!(data.exists() && target.path().join("pled").exists());
}

#[tokio::test]
async fn peek_yes_shows_the_script_and_goes_on() {
    if !tools_present() {
        return;
    }
    let (dl, target, home) = dirs();
    fake_build(dl.path(), "1.1.0");
    let mut run = Run::new(dl.path(), target.path(), home.path());
    run.args = "--peek --yes";
    let out = run.go().await;
    assert!(out.status.success(), "{}", log(&out));
    assert!(
        log(&out).contains("Pled Harness installer"),
        "{}",
        log(&out)
    );
    assert_eq!(version_of(&target.path().join("pled")), "pled 1.1.0");
}

#[tokio::test]
async fn peek_without_yes_and_without_a_terminal_refuses() {
    if !tools_present() || !on_path("setsid") {
        return;
    }
    let (dl, target, home) = dirs();
    fake_build(dl.path(), "1.1.0");
    let mut run = Run::new(dl.path(), target.path(), home.path());
    run.args = "--peek";
    let out = run.go().await;
    assert!(!out.status.success(), "{}", log(&out));
    assert!(log(&out).contains("no terminal"), "{}", log(&out));
    assert_eq!(fs::read_dir(target.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn bad_arguments_print_the_usage_and_exit_2() {
    if !tools_present() {
        return;
    }
    let (dl, target, home) = dirs();
    for args in [
        "--bogus",
        "frobnicate",
        "--purge",
        "uninstall --build",
        "install update",
    ] {
        let mut run = Run::new(dl.path(), target.path(), home.path());
        run.args = args;
        let out = run.go().await;
        assert_eq!(out.status.code(), Some(2), "{args}: {}", log(&out));
        assert!(
            log(&out).contains("Usage: curl -fsSL https://pled.sh"),
            "{args}: {}",
            log(&out)
        );
    }
    assert_eq!(fs::read_dir(target.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn help_prints_the_usage_on_stdout() {
    if !tools_present() {
        return;
    }
    let (dl, target, home) = dirs();
    let mut run = Run::new(dl.path(), target.path(), home.path());
    run.args = "-h";
    let out = run.go().await;
    assert!(out.status.success(), "{}", log(&out));
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("curl -fsSL https://pled.sh | sh -s -- update"),
        "{text}"
    );
}

/// A tiny source tarball, a fake `cargo` that "builds" a fake binary, and fake compilers.
#[tokio::test]
async fn build_compiles_the_published_source_and_installs_the_result() {
    if !tools_present() || !on_path("tar") {
        return;
    }
    let (dl, target, home) = dirs();
    let fakebin = tempfile::tempdir().unwrap();
    let src = tempfile::tempdir().unwrap();
    fs::create_dir_all(src.path().join("pled-harness")).unwrap();
    fs::write(
        src.path().join("pled-harness/Cargo.toml"),
        "[workspace.package]\nversion = \"1.2.0\"\nrust-version = \"1.0\"\n",
    )
    .unwrap();
    let tarball = dl.path().join("pled-harness-src-1.2.0.tar.gz");
    let made = Command::new("tar")
        .arg("-czf")
        .arg(&tarball)
        .arg("-C")
        .arg(src.path())
        .arg("pled-harness")
        .status()
        .unwrap();
    assert!(made.success());
    publish(
        dl.path(),
        "pled-harness-src-1.2.0.tar.gz",
        &fs::read(&tarball).unwrap(),
    );
    // An older source and a newer binary build must not win over source 1.2.0.
    publish(dl.path(), "pled-harness-src-1.0.9.tar.gz", b"not a tarball");
    fake_build(dl.path(), "9.9.9");

    for tool in ["cc", "c++"] {
        let p = fakebin.path().join(tool);
        fs::write(&p, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let cargo = fakebin.path().join("cargo");
    fs::write(
        &cargo,
        "#!/bin/sh\n\
         echo \"$* RUSTFLAGS=$RUSTFLAGS cwd=$(basename \"$PWD\")\" > \"$(dirname \"$0\")/cargo.log\"\n\
         mkdir -p \"$CARGO_TARGET_DIR/release\"\n\
         printf '#!/bin/sh\\necho \"pled 1.2.0 (built)\"\\n' > \"$CARGO_TARGET_DIR/release/pled\"\n\
         chmod 755 \"$CARGO_TARGET_DIR/release/pled\"\n",
    )
    .unwrap();
    fs::set_permissions(&cargo, fs::Permissions::from_mode(0o755)).unwrap();

    let mut run = Run::new(dl.path(), target.path(), home.path());
    run.args = "install --build";
    run.path_prefix = Some(fakebin.path());
    let out = run.go().await;
    assert!(out.status.success(), "{}", log(&out));
    assert_eq!(
        version_of(&target.path().join("pled")),
        "pled 1.2.0 (built)"
    );
    assert_eq!(
        fs::read_link(target.path().join("pled-harness")).unwrap(),
        Path::new("pled")
    );
    let cargo_log = fs::read_to_string(fakebin.path().join("cargo.log")).unwrap();
    assert!(
        cargo_log.starts_with("build --release -p pled-harness --locked"),
        "{cargo_log}"
    );
    assert!(
        cargo_log.contains("RUSTFLAGS=-C target-cpu=native cwd=pled-harness"),
        "{cargo_log}"
    );
    assert!(!cargo_log.contains("--no-default-features"), "{cargo_log}");
    // The build tree (GBs in real life) is gone after a good install.
    assert!(!home.path().join("cache/pled-harness-build/1.2.0").exists());
    assert_eq!(fs::read_dir(target.path()).unwrap().count(), 2);
}

#[tokio::test]
async fn build_on_a_static_libc_system_drops_the_gui() {
    if !tools_present() || !on_path("tar") {
        return;
    }
    let (dl, target, home) = dirs();
    let fakebin = tempfile::tempdir().unwrap();
    let src = tempfile::tempdir().unwrap();
    fs::create_dir_all(src.path().join("pled-harness")).unwrap();
    fs::write(
        src.path().join("pled-harness/Cargo.toml"),
        "[workspace.package]\n",
    )
    .unwrap();
    let tarball = src.path().join("s.tar.gz");
    let made = Command::new("tar")
        .arg("-czf")
        .arg(&tarball)
        .arg("-C")
        .arg(src.path())
        .arg("pled-harness")
        .status()
        .unwrap();
    assert!(made.success());
    publish(
        dl.path(),
        "pled-harness-src-1.2.0.tar.gz",
        &fs::read(&tarball).unwrap(),
    );
    let cc = fakebin.path().join("cc");
    fs::write(&cc, "#!/bin/sh\n").unwrap();
    fs::set_permissions(&cc, fs::Permissions::from_mode(0o755)).unwrap();
    let cargo = fakebin.path().join("cargo");
    fs::write(
        &cargo,
        "#!/bin/sh\n\
         echo \"$*\" > \"$(dirname \"$0\")/cargo.log\"\n\
         mkdir -p \"$CARGO_TARGET_DIR/release\"\n\
         printf '#!/bin/sh\\necho \"pled 1.2.0\"\\n' > \"$CARGO_TARGET_DIR/release/pled\"\n\
         chmod 755 \"$CARGO_TARGET_DIR/release/pled\"\n",
    )
    .unwrap();
    fs::set_permissions(&cargo, fs::Permissions::from_mode(0o755)).unwrap();
    let mut run = Run::new(dl.path(), target.path(), home.path());
    run.args = "--build";
    run.path_prefix = Some(fakebin.path());
    run.env = vec![("PLED_VARIANT", "musl"), ("PLED_DESKTOP", "1")];
    let out = run.go().await;
    assert!(out.status.success(), "{}", log(&out));
    let cargo_log = fs::read_to_string(fakebin.path().join("cargo.log")).unwrap();
    assert_eq!(
        cargo_log.trim(),
        "build --release -p pled-harness --locked --no-default-features --features acp,mimalloc"
    );
    // A headless build cannot open a desktop window or handle pairing links.
    let apps = home.path().join("data/applications");
    assert!(!apps.join("pled.desktop").exists());
    assert!(!apps.join("pled-url-handler.desktop").exists());
}

/// A PATH prefix that makes `uname -s` say Git Bash, plus a `powershell.exe` that records its argv
/// (one argument per line) in `<dir>/argv` when `powershell` is set.
fn git_bash_stubs(powershell: bool) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let put = |name: &str, body: &str| {
        let path = dir.path().join(name);
        fs::write(&path, body).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    };
    put(
        "uname",
        "#!/bin/sh\nif [ \"$1\" = -s ]; then echo MINGW64_NT-10.0-19045; else exec /bin/uname \"$@\"; fi\n",
    );
    if powershell {
        put(
            "powershell.exe",
            &format!(
                "#!/bin/sh\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done > '{}/argv'\n",
                dir.path().display()
            ),
        );
    }
    dir
}

async fn run_on_git_bash(args: &str, powershell: bool) -> (Output, String) {
    let (dl, target, home) = dirs();
    let stubs = git_bash_stubs(powershell);
    let mut run = Run::new(dl.path(), target.path(), home.path());
    run.args = args;
    run.path_prefix = Some(stubs.path());
    let out = run.go().await;
    let argv = fs::read_to_string(stubs.path().join("argv")).unwrap_or_default();
    (out, argv)
}

#[tokio::test]
async fn git_bash_hands_the_command_to_powershell() {
    if !tools_present() {
        return;
    }
    for (args, want) in [
        ("", "install"),
        ("update", "update"),
        ("uninstall --purge --yes", "uninstall --yes --purge"),
    ] {
        let (out, argv) = run_on_git_bash(args, true).await;
        assert!(out.status.success(), "{args}: {}", log(&out));
        let mut lines = argv.lines();
        assert_eq!(lines.next(), Some("-NoProfile"), "{args}: {argv}");
        assert_eq!(lines.next(), Some("-Command"), "{args}: {argv}");
        let line = lines.next().unwrap_or_default();
        assert!(
            line.starts_with("iex \"& {$(irm http://127.0.0.1:")
                && line.ends_with(&format!("/install.ps1)}} {want}\"")),
            "{args}: {line}"
        );
        assert_eq!(lines.next(), None, "{args}: {argv}");
    }
}

#[tokio::test]
async fn git_bash_without_powershell_prints_the_irm_line() {
    if !tools_present() {
        return;
    }
    let (out, _) = run_on_git_bash("", false).await;
    assert_eq!(out.status.code(), Some(1), "{}", log(&out));
    assert!(
        log(&out).contains("irm https://pled.sh | iex"),
        "{}",
        log(&out)
    );
}

#[tokio::test]
async fn git_bash_build_points_to_wsl2() {
    if !tools_present() {
        return;
    }
    let (out, argv) = run_on_git_bash("install --build", true).await;
    assert_eq!(out.status.code(), Some(1), "{}", log(&out));
    assert!(log(&out).contains("WSL2"), "{}", log(&out));
    assert!(argv.is_empty(), "{argv}");
}

#[tokio::test]
async fn termux_android_aarch64_installs_into_prefix_bin_and_verifies_sha256() {
    if !tools_present() {
        return;
    }
    let (dl, _unused_target, home) = dirs();
    let prefix = tempfile::tempdir().unwrap();
    let stubs = tempfile::tempdir().unwrap();
    let uname = stubs.path().join("uname");
    fs::write(
        &uname,
        "#!/bin/sh\ncase \"$1\" in -s) echo Linux ;; -m) echo aarch64 ;; *) exec /bin/uname \"$@\" ;; esac\n",
    )
    .unwrap();
    fs::set_permissions(&uname, fs::Permissions::from_mode(0o755)).unwrap();

    let body = format!("{HARNESS}echo 'pled 1.2.3'\n");
    publish(
        dl.path(),
        "pled-harness-1.2.3-aarch64-android",
        body.as_bytes(),
    );
    // Also publish a newer x86_64 build to confirm Android picks its own artifact.
    fake_build(dl.path(), "9.9.9");

    let mut run = Run::new(dl.path(), prefix.path(), home.path());
    run.path_prefix = Some(stubs.path());
    run.env = vec![
        ("TERMUX_VERSION", "0.118.1"),
        ("PREFIX", prefix.path().to_str().unwrap()),
        ("PLED_INSTALL_DIR", ""),
        ("PLED_VARIANT", ""),
    ];
    let out = run.go().await;
    assert!(out.status.success(), "{}", log(&out));
    let bin = prefix.path().join("bin/pled");
    assert_eq!(version_of(&bin), "pled 1.2.3");
    assert!(!home.path().join("data/applications/pled.desktop").exists());

    // Tampered sha256 must fail without installing.
    let prefix2 = tempfile::tempdir().unwrap();
    let sha = dl.path().join("pled-harness-1.2.3-aarch64-android.sha256");
    fs::write(&sha, format!("{}  pled\n", "f".repeat(64))).unwrap();
    let mut bad = Run::new(dl.path(), prefix2.path(), home.path());
    bad.path_prefix = Some(stubs.path());
    bad.env = vec![
        ("TERMUX_VERSION", "0.118.1"),
        ("PREFIX", prefix2.path().to_str().unwrap()),
        ("PLED_INSTALL_DIR", ""),
        ("PLED_VARIANT", ""),
    ];
    let out = bad.go().await;
    assert!(!out.status.success(), "{}", log(&out));
    assert!(log(&out).contains("sha256 mismatch"), "{}", log(&out));
    assert!(!prefix2.path().join("bin/pled").exists());
}

#[tokio::test]
async fn installs_updates_and_uninstalls_three_binary_tarball_bundle() {
    if !tools_present() || !on_path("tar") {
        return;
    }
    let (dl, target, home) = dirs();
    let make_bundle = |version: &str| {
        let stage = tempfile::tempdir().unwrap();
        fs::write(
            stage.path().join("pled"),
            format!("{HARNESS}echo 'pled {version}'\n"),
        )
        .unwrap();
        fs::write(
            stage.path().join("pled-daemon"),
            format!("#!/bin/sh\necho 'pled-daemon {version}'\n"),
        )
        .unwrap();
        fs::write(
            stage.path().join("pled-doc-worker"),
            format!("#!/bin/sh\necho 'pled-doc-worker {version}'\n"),
        )
        .unwrap();
        let out_name = format!("pled-harness-{version}-x86_64-linux-v3.tar.gz");
        let out_path = dl.path().join(&out_name);
        let status = Command::new("tar")
            .args([
                "-czf",
                out_path.to_str().unwrap(),
                "-C",
                stage.path().to_str().unwrap(),
                "pled",
                "pled-daemon",
                "pled-doc-worker",
            ])
            .status()
            .unwrap();
        assert!(status.success());
        fs::write(
            dl.path().join(format!("{out_name}.sha256")),
            format!("{}  {out_name}\n", sha256_hex(&out_path)),
        )
        .unwrap();
    };

    make_bundle("1.3.0");
    let out = Run::new(dl.path(), target.path(), home.path()).go().await;
    assert!(out.status.success(), "{}", log(&out));
    assert_eq!(version_of(&target.path().join("pled")), "pled 1.3.0");
    assert_eq!(
        version_of(&target.path().join("pled-daemon")),
        "pled-daemon 1.3.0"
    );
    assert_eq!(
        version_of(&target.path().join("pled-doc-worker")),
        "pled-doc-worker 1.3.0"
    );

    make_bundle("1.4.0");
    let mut upd = Run::new(dl.path(), target.path(), home.path());
    upd.args = "update";
    let out = upd.go().await;
    assert!(out.status.success(), "{}", log(&out));
    assert_eq!(version_of(&target.path().join("pled")), "pled 1.4.0");
    assert_eq!(
        version_of(&target.path().join("pled-daemon")),
        "pled-daemon 1.4.0"
    );
    assert_eq!(
        version_of(&target.path().join("pled-doc-worker")),
        "pled-doc-worker 1.4.0"
    );

    let mut uninst = Run::new(dl.path(), target.path(), home.path());
    uninst.args = "uninstall";
    let out = uninst.go().await;
    assert!(out.status.success(), "{}", log(&out));
    for name in ["pled", "pled-daemon", "pled-doc-worker", "pled-harness"] {
        assert!(!target.path().join(name).exists(), "{name} still exists");
    }
}
