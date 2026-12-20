//! A screenshot of a web page, taken on request by a browser the user already has, in headless
//! mode. No embedded web view and no new dependency: Chromium-family browsers and Firefox can
//! write a PNG of a page from the command line.
//!
//! Safeguards: a throw-away profile folder (no cookies, history or extensions of the user's),
//! a fixed window size, [`TIMEOUT`], the whole process group killed after (a Chromium leaves
//! helpers behind otherwise), the temp folder removed, and the PNG read into memory capped by
//! [`MAX_PNG_BYTES`]. Costs CPU only while it shoots; nothing runs at rest.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use pled_harness_i18n::t;

/// How long a shot may take before the browser is killed.
pub const TIMEOUT: Duration = Duration::from_secs(15);
/// The viewport the page is drawn in.
pub const WINDOW: (u32, u32) = (1280, 800);
/// Largest screenshot read back.
const MAX_PNG_BYTES: u64 = 32 * 1024 * 1024;
/// How often the wait looks at the browser (only while one runs).
const POLL: Duration = Duration::from_millis(50);

/// Browsers looked up in `PATH`, in this order.
#[cfg(not(windows))]
const CHROMIUM_NAMES: &[&str] = &[
    "chromium",
    "chromium-browser",
    "google-chrome",
    "google-chrome-stable",
    "brave",
    "brave-browser",
    "microsoft-edge",
    "microsoft-edge-stable",
];
#[cfg(not(windows))]
const FIREFOX_NAMES: &[&str] = &["firefox"];
// Windows installs browsers away from `PATH` (see `installed_candidates`); these are for the
// rare portable or shimmed installs that do put them there.
#[cfg(windows)]
const CHROMIUM_NAMES: &[&str] = &["msedge.exe", "chrome.exe", "brave.exe", "chromium.exe"];
#[cfg(windows)]
const FIREFOX_NAMES: &[&str] = &["firefox.exe"];
/// macOS app bundles, after `PATH`.
#[cfg(not(windows))]
const MAC_BUNDLES: &[(&str, Engine)] = &[
    (
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        Engine::Chromium,
    ),
    (
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
        Engine::Chromium,
    ),
    (
        "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
        Engine::Chromium,
    ),
    (
        "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        Engine::Chromium,
    ),
    (
        "/Applications/Firefox.app/Contents/MacOS/firefox",
        Engine::Firefox,
    ),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    Chromium,
    Firefox,
}

/// A browser found on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Browser {
    pub engine: Engine,
    pub program: PathBuf,
}

#[derive(Debug)]
pub enum PreviewError {
    NoBrowser,
    Timeout,
    NoScreenshot,
    Io(std::io::Error),
}

impl std::fmt::Display for PreviewError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoBrowser => f.write_str(&t!("transcript-preview-error-no-browser")),
            Self::Timeout => f.write_str(&t!(
                "transcript-preview-error-timeout",
                secs = TIMEOUT.as_secs()
            )),
            Self::NoScreenshot => f.write_str(&t!("transcript-preview-error-no-screenshot")),
            Self::Io(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for PreviewError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::NoBrowser | Self::Timeout | Self::NoScreenshot => None,
        }
    }
}

impl From<std::io::Error> for PreviewError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

/// The first browser among `PATH`'s entries (`path_var`), Chromium-family names first, then
/// the platform's own install locations (macOS app bundles, Windows Program Files). `is_file`
/// is the existence test (injected for tests).
pub fn find_browser(path_var: Option<&OsStr>, is_file: impl Fn(&Path) -> bool) -> Option<Browser> {
    let dirs: Vec<PathBuf> = path_var
        .map(|var| std::env::split_paths(var).collect())
        .unwrap_or_default();
    let in_path = |names: &[&str], engine: Engine| {
        names.iter().find_map(|name| {
            dirs.iter()
                .map(|dir| dir.join(name))
                .find(|candidate| is_file(candidate))
                .map(|program| Browser { engine, program })
        })
    };
    in_path(CHROMIUM_NAMES, Engine::Chromium)
        .or_else(|| in_path(FIREFOX_NAMES, Engine::Firefox))
        .or_else(|| {
            installed_candidates()
                .into_iter()
                .find(|(path, _)| is_file(path))
                .map(|(program, engine)| Browser { engine, program })
        })
}

/// Browsers installed outside `PATH`, Chromium-family first, in preference order.
#[cfg(not(windows))]
fn installed_candidates() -> Vec<(PathBuf, Engine)> {
    MAC_BUNDLES
        .iter()
        .map(|(path, engine)| (PathBuf::from(path), *engine))
        .collect()
}

/// Browsers installed outside `PATH`, Chromium-family first, in preference order. Edge ships
/// with Windows, so a screenshot always has a browser; the rest are where installers put them.
#[cfg(windows)]
fn installed_candidates() -> Vec<(PathBuf, Engine)> {
    const RELS: [(&str, Engine); 4] = [
        (r"Microsoft\Edge\Application\msedge.exe", Engine::Chromium),
        (r"Google\Chrome\Application\chrome.exe", Engine::Chromium),
        (
            r"BraveSoftware\Brave-Browser\Application\brave.exe",
            Engine::Chromium,
        ),
        (r"Mozilla Firefox\firefox.exe", Engine::Firefox),
    ];
    let mut found = Vec::new();
    // A browser's own root first, then the others: Edge is what every Windows has.
    for root in ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)"] {
        let Some(root) = std::env::var_os(root).filter(|value| !value.is_empty()) else {
            continue;
        };
        found.extend(
            RELS.iter()
                .map(|(rel, engine)| (PathBuf::from(&root).join(rel), *engine)),
        );
    }
    found
}

/// The arguments that make `engine` write a screenshot of `url` to `png`, with `profile` as
/// its throw-away profile folder.
pub fn screenshot_args(engine: Engine, url: &str, png: &Path, profile: &Path) -> Vec<OsString> {
    let (w, h) = WINDOW;
    let mut args: Vec<OsString> = Vec::new();
    let mut flag = |text: String| args.push(OsString::from(text));
    match engine {
        Engine::Chromium => {
            flag("--headless=new".into());
            flag(format!("--screenshot={}", png.display()));
            flag(format!("--window-size={w},{h}"));
            flag("--hide-scrollbars".into());
            flag(format!("--user-data-dir={}", profile.display()));
            flag("--no-first-run".into());
            flag("--no-default-browser-check".into());
            flag("--disable-gpu".into());
            flag(url.to_owned());
        }
        Engine::Firefox => {
            flag("--headless".into());
            flag("--no-remote".into());
            flag("--profile".into());
            flag(profile.display().to_string());
            flag("--screenshot".into());
            flag(png.display().to_string());
            flag(format!("--window-size={w},{h}"));
            flag(url.to_owned());
        }
    }
    args
}

/// Shoots `url` with the first browser found; the PNG's bytes. Blocking (up to [`TIMEOUT`]):
/// run it off the UI thread.
pub fn capture(url: &str) -> Result<Vec<u8>, PreviewError> {
    let browser = find_browser(std::env::var_os("PATH").as_deref(), Path::is_file)
        .ok_or(PreviewError::NoBrowser)?;
    let scratch = Scratch::new()?;
    let png = scratch.path.join("shot.png");
    let profile = scratch.path.join("profile");
    std::fs::create_dir_all(&profile)?;
    let mut command = Command::new(&browser.program);
    command
        .args(screenshot_args(browser.engine, url, &png, &profile))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        // Its own process group: the kill below reaches every helper the browser started.
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // No console window flashes for the headless browser.
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn()?;
    match wait_for(&mut child, TIMEOUT) {
        Ok(true) => {}
        Ok(false) => {
            kill_tree(&mut child);
            return Err(PreviewError::Timeout);
        }
        Err(error) => {
            kill_tree(&mut child);
            return Err(error.into());
        }
    }
    let len = std::fs::metadata(&png)
        .map_err(|_| PreviewError::NoScreenshot)?
        .len();
    if len == 0 || len > MAX_PNG_BYTES {
        return Err(PreviewError::NoScreenshot);
    }
    Ok(std::fs::read(&png)?)
}

/// `true` when the browser exited within `timeout`.
fn wait_for(child: &mut Child, timeout: Duration) -> std::io::Result<bool> {
    let deadline = Instant::now() + timeout;
    loop {
        if child.try_wait()?.is_some() {
            return Ok(true);
        }
        if Instant::now() >= deadline {
            return Ok(false);
        }
        std::thread::sleep(POLL);
    }
}

/// Kills the browser and its helpers. Only for a browser not yet reaped.
fn kill_tree(child: &mut Child) {
    #[cfg(unix)]
    if let Ok(pid) = libc::pid_t::try_from(child.id()) {
        // SAFETY: `kill` takes no pointers; a negative pid names the group `process_group(0)`
        // made for this browser, so nothing outside it is signalled.
        unsafe {
            libc::kill(-pid, libc::SIGKILL);
        }
    }
    // Windows: `Child::kill` ends only the browser; `taskkill /T` takes the helpers it started
    // (they hold the profile folder, so the scratch cleanup would fail on them). The tree is
    // walked while the parent is still alive, so it runs before the kill and the wait.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        let _ = Command::new("taskkill")
            .args(["/F", "/T", "/PID", &child.id().to_string()])
            .creation_flags(0x0800_0000)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// A fresh temp folder, removed on drop.
struct Scratch {
    path: PathBuf,
}

impl Scratch {
    fn new() -> std::io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "pled-preview-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        // A leftover of a crashed run under the same name goes first.
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir(&path)?;
        Ok(Self { path })
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[cfg(test)]
#[path = "preview_tests.rs"]
mod preview_tests;
