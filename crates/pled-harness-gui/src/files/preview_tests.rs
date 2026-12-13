#[cfg(not(windows))]
use std::collections::HashSet;
#[cfg(not(windows))]
use std::ffi::OsString;

use super::*;

#[cfg(not(windows))]
fn path_var(dirs: &[&str]) -> OsString {
    std::env::join_paths(dirs).expect("join")
}

#[cfg(not(windows))]
fn exists(files: &[&str]) -> impl Fn(&Path) -> bool {
    let set: HashSet<PathBuf> = files.iter().map(PathBuf::from).collect();
    move |path| set.contains(path)
}

// POSIX names and macOS bundles; the Windows lookup is the same function with its own table.
#[cfg(not(windows))]
#[test]
fn chromium_family_wins_over_firefox_and_path_order_counts() {
    let var = path_var(&["/usr/local/bin", "/usr/bin"]);
    let found = find_browser(
        Some(&var),
        exists(&[
            "/usr/bin/firefox",
            "/usr/bin/google-chrome",
            "/usr/local/bin/brave",
        ]),
    );
    // `google-chrome` comes before `brave` in the name order, whatever the folder.
    assert_eq!(
        found,
        Some(Browser {
            engine: Engine::Chromium,
            program: "/usr/bin/google-chrome".into(),
        })
    );
    let found = find_browser(Some(&var), exists(&["/usr/bin/firefox"]));
    assert_eq!(found.map(|b| b.engine), Some(Engine::Firefox));
}

#[cfg(not(windows))]
#[test]
fn mac_bundles_come_after_path_and_nothing_is_none() {
    let firefox_app = "/Applications/Firefox.app/Contents/MacOS/firefox";
    let found = find_browser(None, exists(&[firefox_app]));
    assert_eq!(found.map(|b| b.program), Some(PathBuf::from(firefox_app)));
    assert_eq!(find_browser(Some(&path_var(&["/bin"])), exists(&[])), None);
}

#[test]
fn chromium_arguments_carry_the_safeguards() {
    let args = screenshot_args(
        Engine::Chromium,
        "http://localhost:3000/",
        Path::new("/tmp/s/shot.png"),
        Path::new("/tmp/s/profile"),
    );
    let args: Vec<String> = args
        .into_iter()
        .map(|arg| arg.into_string().expect("utf8"))
        .collect();
    assert_eq!(
        args,
        vec![
            "--headless=new",
            "--screenshot=/tmp/s/shot.png",
            "--window-size=1280,800",
            "--hide-scrollbars",
            "--user-data-dir=/tmp/s/profile",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-gpu",
            "http://localhost:3000/",
        ]
    );
}

#[test]
fn firefox_arguments_use_a_temp_profile() {
    let args: Vec<String> = screenshot_args(
        Engine::Firefox,
        "file:///tmp/a.html",
        Path::new("/tmp/s/shot.png"),
        Path::new("/tmp/s/profile"),
    )
    .into_iter()
    .map(|arg| arg.into_string().expect("utf8"))
    .collect();
    assert_eq!(
        args,
        vec![
            "--headless",
            "--no-remote",
            "--profile",
            "/tmp/s/profile",
            "--screenshot",
            "/tmp/s/shot.png",
            "--window-size=1280,800",
            "file:///tmp/a.html",
        ]
    );
}

/// A real shot: `PLED_PREVIEW_URL=http://127.0.0.1:8000/ cargo test -p pled-harness-gui real_capture --
/// --ignored`.
#[test]
#[ignore = "launches the browser installed on this computer"]
fn real_capture() {
    let url = std::env::var("PLED_PREVIEW_URL").unwrap_or_else(|_| "about:blank".into());
    let started = Instant::now();
    let png = capture(&url).expect("capture");
    assert!(png.starts_with(b"\x89PNG"), "not a PNG");
    eprintln!("{} bytes in {:?}", png.len(), started.elapsed());
}
