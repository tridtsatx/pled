//! Which file an update replaces, and whether Pled Harness may touch it.

use std::path::{Path, PathBuf};

use pled_harness_types::UpdateSource;

/// A binary under one of these belongs to a package manager (or a store that is
/// read-only anyway): its owner updates it, not Pled Harness. Unix paths.
const PACKAGE_PREFIXES: &[&str] = &[
    "/usr/bin",
    "/usr/sbin",
    "/usr/lib",
    "/usr/libexec",
    "/usr/share",
    "/bin",
    "/sbin",
    "/nix/store",
    "/snap",
    "/var/lib/flatpak",
    "/var/lib/snapd",
];

/// Windows installs owned by a package manager or an admin, with the package manager
/// (or the admin install) that should update them instead. Compared case-insensitively
/// against the exe's path with `/` as separator: NTFS does not care about case.
const WINDOWS_OWNERS: &[(&str, &str)] = &[
    ("/windowsapps/", "Microsoft Store"),
    ("/scoop/apps/", "scoop"),
    ("/scoop/shims/", "scoop"),
    ("/winget/packages/", "winget"),
    ("/winget/links/", "winget"),
    ("/chocolatey/lib/", "Chocolatey"),
    ("/chocolatey/bin/", "Chocolatey"),
];

/// `%ProgramFiles%` and `%ProgramFiles(x86)%` are admin-writable only: an update there
/// needs elevation, and the installer owns it.
const PROGRAM_FILES: &str = "program files";
const PROGRAM_FILES_X86: &str = "program files (x86)";

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum NotReplaceable {
    #[error("cannot locate the running binary: {0}")]
    Unknown(String),
    #[error("{} belongs to a package manager", .0.display())]
    PackageManager(PathBuf),
    /// A known package manager or an admin install.
    #[error("{} is managed by {owner}; update it with {owner}", path.display())]
    Managed { path: PathBuf, owner: String },
    #[error("the directory {} is not writable", .0.display())]
    ReadOnlyDir(PathBuf),
    /// A macOS app bundle is code-signed as a whole: swapping the binary inside it would
    /// invalidate the signature, so the whole bundle is replaced by the installer.
    #[error("{} is inside a signed app bundle", .0.display())]
    AppBundle(PathBuf),
}

impl NotReplaceable {
    pub fn update_source(&self) -> UpdateSource {
        match self {
            Self::Managed { owner, .. } => UpdateSource::Managed(owner.clone()),
            Self::PackageManager(_) => UpdateSource::PackageManager,
            Self::Unknown(_) | Self::ReadOnlyDir(_) | Self::AppBundle(_) => UpdateSource::default(),
        }
    }
}

/// The running binary, symlinks resolved: the file an update would replace.
pub fn replaceable_exe() -> Result<PathBuf, NotReplaceable> {
    let exe = std::env::current_exe().map_err(|err| NotReplaceable::Unknown(err.to_string()))?;
    check(&exe)
}

/// [`replaceable_exe`] for `exe`.
pub fn check(exe: &Path) -> Result<PathBuf, NotReplaceable> {
    let resolved = resolve(exe);
    if let Some(owner) = windows_owner(&resolved.to_string_lossy(), cfg!(windows)) {
        return Err(NotReplaceable::Managed {
            path: resolved,
            owner: owner.to_string(),
        });
    }
    if resolved
        .components()
        .any(|part| part.as_os_str() == "Cellar")
    {
        return Err(NotReplaceable::Managed {
            path: resolved,
            owner: "Homebrew".into(),
        });
    }
    if PACKAGE_PREFIXES
        .iter()
        .any(|prefix| resolved.starts_with(prefix))
    {
        return Err(NotReplaceable::PackageManager(resolved));
    }
    if resolved.to_string_lossy().contains(".app/Contents/") {
        return Err(NotReplaceable::AppBundle(resolved));
    }
    let dir = resolved
        .parent()
        .ok_or_else(|| NotReplaceable::Unknown(resolved.display().to_string()))?;
    if !dir_writable(dir) {
        return Err(NotReplaceable::ReadOnlyDir(dir.to_path_buf()));
    }
    Ok(resolved)
}

/// The package manager or admin install that owns `path` on Windows, if any: a
/// `\`- or `/`-separated path under a known managed directory is refused. Pure, so
/// it is tested on every platform.
pub fn windows_owner(path: &str, is_windows: bool) -> Option<&'static str> {
    if !is_windows {
        return None;
    }
    let lower = path.replace('\\', "/").to_lowercase();
    if let Some((_, owner)) = WINDOWS_OWNERS
        .iter()
        .find(|(segment, _)| lower.contains(segment))
    {
        return Some(owner);
    }
    let admin = lower
        .split('/')
        .any(|part| part == PROGRAM_FILES || part == PROGRAM_FILES_X86);
    admin.then_some("Pled Setup")
}

/// Symlinks followed. Linux reports the path of an exe that was replaced since it
/// started as `/path/pled (deleted)`; the file to replace is `/path/pled`.
fn resolve(exe: &Path) -> PathBuf {
    let mut text = exe.to_string_lossy().into_owned();
    if let Some(stripped) = text.strip_suffix(" (deleted)") {
        text = stripped.to_string();
    }
    let path = PathBuf::from(text);
    std::fs::canonicalize(&path).unwrap_or(path)
}

/// Whether a file can be created in `dir`: the permission bits say little (ACLs, a
/// read-only mount), so ask the filesystem with a file that is removed at once.
fn dir_writable(dir: &Path) -> bool {
    tempfile::Builder::new()
        .prefix(".pled-probe-")
        .tempfile_in(dir)
        .is_ok()
}
