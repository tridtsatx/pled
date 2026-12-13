#![cfg(target_os = "linux")]

//! Run explicitly on a release host. Even the unfixed script only sees disposable paths.

use std::fs;
use std::path::Path;
use std::process::Command;

fn run(dir: &Path, program: &str, args: &[&str]) {
    let status = Command::new(program)
        .current_dir(dir)
        .env("CARGO_TARGET_DIR", dir.join("target"))
        .args(args)
        .status()
        .unwrap();
    assert!(status.success(), "{program} {args:?}: {status}");
}

#[test]
#[ignore = "runs the release script, git and nested cargo builds"]
fn verification_preserves_an_inherited_target_on_success_and_failure() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let repo = root.join("pled-harness");
    let target = root.join("external target");
    let scratch = root.join("scratch");
    for dir in [
        repo.join("scripts"),
        repo.join("src"),
        target.clone(),
        scratch.clone(),
    ] {
        fs::create_dir_all(dir).unwrap();
    }
    let script = repo.join("scripts/source-tarball.sh");
    fs::copy(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../scripts/source-tarball.sh"
        ),
        &script,
    )
    .unwrap();
    for name in ["pgpui", "rush-p"] {
        let fork = root.join(name);
        fs::create_dir_all(fork.join("lib/src")).unwrap();
        fs::write(
            fork.join("Cargo.toml"),
            "[workspace]\nmembers = [\"lib\"]\n",
        )
        .unwrap();
        fs::write(
            fork.join("lib/Cargo.toml"),
            format!("[package]\nname = \"{name}\"\nversion = \"1.0.0\"\n"),
        )
        .unwrap();
        fs::write(fork.join("lib/src/lib.rs"), "pub const ONE: u8 = 1;").unwrap();
        run(&fork, "cargo", &["generate-lockfile", "--offline"]);
    }
    fs::write(
        repo.join("Cargo.toml"),
        r#"[package]
name = "pled-harness"
version = "1.0.0"
edition = "2024"
[[bin]]
name = "pled"
path = "src/main.rs"
[dependencies]
pgpui = { path = "../pgpui/lib" }
rush-p = { path = "../rush-p/lib" }
"#,
    )
    .unwrap();
    fs::write(
        repo.join("src/main.rs"),
        r#"fn main() {
    assert_eq!(std::env::args().nth(1).as_deref(), Some("--version"));
    assert_eq!(pgpui::ONE + rush_p::ONE, 2);
    println!("pled 1.0.0");
    if std::env::var_os("FAIL_VERSION").is_some() { std::process::exit(42); }
}"#,
    )
    .unwrap();
    run(&repo, "cargo", &["generate-lockfile", "--offline"]);
    run(&repo, "git", &["init", "-q"]);
    run(&repo, "git", &["add", "Cargo.toml", "Cargo.lock", "src"]);
    run(
        &repo,
        "git",
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "fixture",
        ],
    );

    let marker = target.join("marker");
    fs::write(&marker, "keep").unwrap();
    for fail in [false, true] {
        let mut cmd = Command::new("bash");
        cmd.arg(&script)
            .current_dir(&repo)
            .arg("--verify")
            .env("CARGO_TARGET_DIR", &target)
            .env("CARGO_NET_OFFLINE", "true")
            .env("TMPDIR", &scratch)
            .env_remove("FAIL_VERSION");
        if fail {
            cmd.env("FAIL_VERSION", "1");
        }
        let result = cmd.output().unwrap();
        assert_eq!(fs::read_to_string(&marker).unwrap(), "keep");
        assert_eq!(fs::read_dir(&target).unwrap().count(), 1);
        assert_eq!(fs::read_dir(&scratch).unwrap().count(), 0);
        assert_eq!(
            result.status.code(),
            Some(if fail { 42 } else { 0 }),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
}
