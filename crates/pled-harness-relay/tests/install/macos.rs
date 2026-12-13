//! The macOS path of `install.sh`, run on Linux: `uname`, `hdiutil` and `ditto` are small
//! stand-ins on PATH (the script itself has no test hooks). The "disk image" is a tar of
//! `Pled Harness.app`, which the fake `hdiutil attach` unpacks into the mount point.

use super::*;

const APP: &str = "Pled Harness.app";

/// A PATH dir with a `uname` that says Darwin on `arch`, plus `hdiutil` and `ditto`.
fn mac_tools(arch: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let tool = |name: &str, body: &str| {
        let path = dir.path().join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    };
    tool(
        "uname",
        &format!("case \"$1\" in -s) echo Darwin ;; -m) echo {arch} ;; *) exit 1 ;; esac"),
    );
    tool(
        "hdiutil",
        "verb=$1\n\
         for a in \"$@\"; do last=$a; done\n\
         case $verb in\n\
         attach) while [ $# -gt 0 ]; do [ \"$1\" = -mountpoint ] && mp=$2; shift; done\n\
                 tar -xf \"$last\" -C \"$mp\" ;;\n\
         detach) rm -rf \"$last\"/* ;;\n\
         esac",
    );
    tool("ditto", "cp -R \"$1\" \"$2\"");
    dir
}

/// Publishes `pled-harness-<version>-aarch64-macos.dmg`: a tar holding the app, whose binary prints
/// its version like the real one.
fn fake_dmg(dl: &Path, version: &str) {
    let src = tempfile::tempdir().unwrap();
    let bin = src.path().join(APP).join("Contents/MacOS");
    fs::create_dir_all(&bin).unwrap();
    fs::write(
        bin.parent().unwrap().join("Info.plist"),
        include_str!("../../../../scripts/macos/Info.plist.in"),
    )
    .unwrap();
    fs::write(
        bin.join("pled"),
        format!(
            "{HARNESS}case \"$1\" in\n  --version) echo 'pled {version} (abc1234)' ;;\n  daemon) echo \"$*\" > \"$0.stopped\" ;;\nesac\n"
        ),
    )
    .unwrap();
    fs::set_permissions(bin.join("pled"), fs::Permissions::from_mode(0o755)).unwrap();
    let tarball = src.path().join("image.tar");
    let made = Command::new("tar")
        .arg("-cf")
        .arg(&tarball)
        .arg("-C")
        .arg(src.path())
        .arg(APP)
        .status()
        .unwrap();
    assert!(made.success());
    publish(
        dl,
        &format!("pled-harness-{version}-aarch64-macos.dmg"),
        &fs::read(&tarball).unwrap(),
    );
}

fn mac_ready() -> bool {
    tools_present() && on_path("tar")
}

fn mac_run<'a>(
    dl: &'a Path,
    target: &'a Path,
    home: &'a Path,
    tools: &'a Path,
    tmp: &'a Path,
    args: &'a str,
) -> Run<'a> {
    let mut run = Run::new(dl, target, home);
    run.args = args;
    run.path_prefix = Some(tools);
    run.env = vec![("TMPDIR", tmp.to_str().unwrap())];
    run
}

#[tokio::test]
async fn installs_the_app_and_links_the_cli_into_it() {
    if !mac_ready() {
        return;
    }
    let (dl, target, home) = dirs();
    let (tools, tmp) = (mac_tools("arm64"), tempfile::tempdir().unwrap());
    for v in ["1.0.9", "1.2.0", "1.0.10"] {
        fake_dmg(dl.path(), v);
    }
    let run = mac_run(
        dl.path(),
        target.path(),
        home.path(),
        tools.path(),
        tmp.path(),
        "",
    );
    let out = run.go().await;
    assert!(out.status.success(), "{}", log(&out));
    let apps = home.path().join("Applications");
    let binary = apps.join(APP).join("Contents/MacOS/pled");
    assert!(binary.is_file(), "{}", log(&out));
    // `pled` leads into the app, the short name into `pled`; nothing else is left behind.
    assert_eq!(fs::read_link(target.path().join("pled")).unwrap(), binary);
    assert_eq!(
        fs::read_link(target.path().join("pled-harness")).unwrap(),
        Path::new("pled")
    );
    assert_eq!(
        version_of(&target.path().join("pled")),
        "pled 1.2.0 (abc1234)"
    );
    assert_eq!(fs::read_dir(target.path()).unwrap().count(), 2);
    assert_eq!(fs::read_dir(&apps).unwrap().count(), 1);
    assert_eq!(
        fs::read_dir(tmp.path()).unwrap().count(),
        0,
        "temp files left"
    );
    assert!(!home.path().join("data/applications").exists());
}

#[tokio::test]
async fn update_replaces_the_app_the_link_points_into() {
    if !mac_ready() {
        return;
    }
    let (dl, target, home) = dirs();
    let (tools, tmp) = (mac_tools("arm64"), tempfile::tempdir().unwrap());
    fake_dmg(dl.path(), "1.0.9");
    let run = mac_run(
        dl.path(),
        target.path(),
        home.path(),
        tools.path(),
        tmp.path(),
        "",
    );
    assert!(run.go().await.status.success());
    fake_dmg(dl.path(), "1.0.10");
    let run = mac_run(
        dl.path(),
        target.path(),
        home.path(),
        tools.path(),
        tmp.path(),
        "update",
    );
    let out = run.go().await;
    assert!(out.status.success(), "{}", log(&out));
    assert_eq!(
        version_of(&target.path().join("pled")),
        "pled 1.0.10 (abc1234)"
    );
    assert_eq!(
        fs::read_dir(home.path().join("Applications"))
            .unwrap()
            .count(),
        1
    );
}

#[tokio::test]
async fn uninstall_removes_the_app_and_both_links_and_nothing_else() {
    if !mac_ready() {
        return;
    }
    let (dl, target, home) = dirs();
    let (tools, tmp) = (mac_tools("arm64"), tempfile::tempdir().unwrap());
    fake_dmg(dl.path(), "1.2.0");
    let run = mac_run(
        dl.path(),
        target.path(),
        home.path(),
        tools.path(),
        tmp.path(),
        "",
    );
    assert!(run.go().await.status.success());
    let apps = home.path().join("Applications");
    fs::create_dir_all(apps.join("Other.app")).unwrap();
    let run = mac_run(
        dl.path(),
        target.path(),
        home.path(),
        tools.path(),
        tmp.path(),
        "uninstall",
    );
    let out = run.go().await;
    assert!(out.status.success(), "{}", log(&out));
    assert!(!apps.join(APP).exists());
    assert!(apps.join("Other.app").exists());
    // Both links are gone; what is left is the marker the fake daemon stop wrote.
    let left: Vec<_> = fs::read_dir(target.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left, [OsString::from("pled.stopped")]);
}

#[tokio::test]
async fn foreign_bundle_is_neither_replaced_nor_removed_and_runtime_falls_back_to_state() {
    if !mac_ready() {
        return;
    }
    let (dl, target, home) = dirs();
    let (tools, tmp) = (mac_tools("arm64"), tempfile::tempdir().unwrap());
    fake_dmg(dl.path(), "1.2.0");
    let app = home.path().join("Applications").join(APP);
    put(
        &app,
        "Contents/Info.plist",
        "<string>dev.hdvt.Pled</string>",
    );
    let bin = app.join("Contents/MacOS/pled");
    put(&app, "Contents/MacOS/pled", "#!/bin/sh\nexit 1\n");
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    symlink(&bin, target.path().join("pled")).unwrap();
    put(home.path(), "state/pled/run/daemon.pid", "1");
    put(home.path(), "state/pled/run/other", "keep");
    for args in ["install", "uninstall --purge --yes"] {
        let mut run = mac_run(
            dl.path(),
            target.path(),
            home.path(),
            tools.path(),
            tmp.path(),
            args,
        );
        run.env.push(("XDG_RUNTIME_DIR", ""));
        let out = run.go().await;
        assert_eq!(
            out.status.success(),
            args.starts_with("uninstall"),
            "{}",
            log(&out)
        );
        assert_eq!(fs::read_link(target.path().join("pled")).unwrap(), bin);
        assert_eq!(fs::read_to_string(&bin).unwrap(), "#!/bin/sh\nexit 1\n");
    }
    assert!(!home.path().join("state/pled/run/daemon.pid").exists());
    assert!(home.path().join("state/pled/run/other").exists());
}

#[tokio::test]
async fn an_intel_mac_is_refused_with_the_reason() {
    if !mac_ready() {
        return;
    }
    let (dl, target, home) = dirs();
    let (tools, tmp) = (mac_tools("x86_64"), tempfile::tempdir().unwrap());
    fake_dmg(dl.path(), "1.2.0");
    let run = mac_run(
        dl.path(),
        target.path(),
        home.path(),
        tools.path(),
        tmp.path(),
        "",
    );
    let out = run.go().await;
    assert!(!out.status.success());
    assert!(log(&out).contains("Apple Silicon"), "{}", log(&out));
    assert!(!home.path().join("Applications").exists());
}
