//! Stamps the build into the app version: `1.1.0+8e7dc6b` (`.dirty` when the
//! work tree had uncommitted changes), so two dev builds that share a semver
//! still tell each other apart (the client replaces an idle daemon of another
//! build). Without git — a source tarball — the version is the crate's alone.

use std::path::Path;
use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8(out.stdout).ok()?;
    Some(text.trim().to_string())
}

fn main() {
    let semver = std::env::var("PLED_RELEASE_VERSION")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| std::env::var("CARGO_PKG_VERSION").unwrap_or_default());
    let commit = git(&["rev-parse", "--short", "HEAD"]).filter(|hash| !hash.is_empty());
    let build = commit.map(|hash| {
        // A new commit, checkout or `git add` reruns this; an unstaged edit
        // alone does not, so `.dirty` reflects the last of those.
        let mut watched = vec![
            "HEAD".to_string(),
            "index".to_string(),
            "packed-refs".to_string(),
        ];
        if let Some(head_ref) = git(&["symbolic-ref", "-q", "HEAD"]) {
            watched.push(head_ref);
        }
        for path in watched {
            if let Some(file) = git(&["rev-parse", "--git-path", &path])
                && Path::new(&file).exists()
            {
                println!("cargo:rerun-if-changed={file}");
            }
        }
        let dirty = git(&["status", "--porcelain", "--untracked-files=no"])
            .is_some_and(|status| !status.is_empty());
        if dirty { format!("{hash}.dirty") } else { hash }
    });
    let (app, display) = match &build {
        Some(build) => (format!("{semver}+{build}"), format!("{semver} ({build})")),
        None => (semver.clone(), semver.clone()),
    };
    println!("cargo:rustc-env=PLED_RELEASE_VERSION={semver}");
    println!("cargo:rustc-env=PLED_APP_VERSION={app}");
    println!("cargo:rustc-env=PLED_DISPLAY_VERSION={display}");
    println!("cargo:rerun-if-env-changed=PLED_RELEASE_VERSION");
    println!("cargo:rerun-if-env-changed=PLED_BUILD_CHANNEL");
    println!("cargo:rerun-if-changed=build.rs");
}
