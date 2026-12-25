//! Protected paths and catastrophic target detection.
//!
//! Classifies paths by blast radius: absolute protection for root, home,
//! system directories, and credential files.
//!
//! One ladder ([`ladder`]) rates every target; each platform only resolves the
//! target into the facts the ladder asks for ([`Resolved`]): the Unix model
//! here, the Windows one in [`windows`] (drive, UNC and MSYS spellings, case
//! folded). `Platform` is data, so the Windows rules run on any host.

use std::path::{Component, Path, PathBuf};

use crate::{Platform, RiskFinding, RiskLevel};

pub(crate) mod windows;

/// Credential stores protected recursively under home directory.
const PROTECTED_CREDENTIAL_SUBPATHS: &[&str] = &[".ssh", ".gnupg", ".aws", ".kube", ".docker"];

/// Shell and login start-up files directly under the home directory: writing
/// any of them runs attacker code on the next shell or login, so a write that
/// targets one is treated like a credential write.
const PROTECTED_STARTUP_FILES: &[&str] = &[
    ".bashrc",
    ".bash_profile",
    ".bash_login",
    ".bash_logout",
    ".bash_aliases",
    ".profile",
    ".zshrc",
    ".zshenv",
    ".zprofile",
    ".zlogin",
    ".zlogout",
    ".kshrc",
    ".cshrc",
    ".tcshrc",
    ".login",
    ".logout",
    ".inputrc",
];

/// Directory roots under home protected wholesale, but individual files within them
/// are allowed to be modified.
const PROTECTED_HOME_SUBPATHS: &[&str] = &[
    ".config",
    ".local",
    ".local/share",
    ".jcode",
    ".claude",
    ".pled",
    "Documents",
    "Desktop",
];

/// Absolute system roots that must never be destroyed.
const PROTECTED_SYSTEM_PATHS: &[&str] = &[
    "/",
    "/bin",
    "/boot",
    "/dev",
    "/etc",
    "/lib",
    "/lib64",
    "/opt",
    "/proc",
    "/root",
    "/sbin",
    "/srv",
    "/sys",
    "/usr",
    "/var",
    "/Applications",
    "/System",
    "/Library",
    "/Users",
    "/home",
];

/// System paths protected recursively: deleting any single file inside them is unacceptable.
const SYSTEM_PATHS_PROTECTED_RECURSIVELY: &[&str] = &[
    "/bin", "/boot", "/dev", "/etc", "/lib", "/lib64", "/proc", "/root", "/sbin", "/sys", "/usr",
    "/var/lib", "/System", "/Library",
];

/// Critical OS, auth, boot, loader, persistence, and network paths under `/etc`
/// that remain `Catastrophic` even for non-destructive writes/copies.
const CRITICAL_ETC_PATHS: &[&str] = &[
    // Identity / Auth
    "/etc/passwd",
    "/etc/passwd-",
    "/etc/shadow",
    "/etc/shadow-",
    "/etc/group",
    "/etc/group-",
    "/etc/gshadow",
    "/etc/gshadow-",
    "/etc/subuid",
    "/etc/subgid",
    "/etc/login.defs",
    "/etc/shells",
    "/etc/nologin",
    "/etc/nsswitch.conf",
    "/etc/pam.conf",
    "/etc/sudoers",
    "/etc/sudoers.d",
    "/etc/pam.d",
    "/etc/security",
    "/etc/polkit-1",
    // SSH / Private keys
    "/etc/ssh",
    "/etc/ssl/private",
    // Boot / Kernel / Loader
    "/etc/fstab",
    "/etc/crypttab",
    "/etc/mtab",
    "/etc/ld.so.preload",
    "/etc/ld.so.conf",
    "/etc/ld.so.conf.d",
    "/etc/ld.so.cache",
    "/etc/sysctl.conf",
    "/etc/sysctl.d",
    "/etc/modules",
    "/etc/modules-load.d",
    "/etc/modprobe.d",
    "/etc/default/grub",
    "/etc/grub.d",
    // Shell / Cron / Init / Network
    "/etc/profile",
    "/etc/profile.d",
    "/etc/bash.bashrc",
    "/etc/bashrc",
    "/etc/zsh",
    "/etc/environment",
    "/etc/crontab",
    "/etc/cron.d",
    "/etc/cron.daily",
    "/etc/cron.hourly",
    "/etc/cron.weekly",
    "/etc/cron.monthly",
    "/etc/cron.allow",
    "/etc/cron.deny",
    "/etc/anacrontab",
    "/etc/hosts",
    "/etc/hosts.allow",
    "/etc/hosts.deny",
    "/etc/resolv.conf",
    "/etc/rc.local",
    "/etc/init.d",
    "/etc/udev",
];

fn is_critical_etc_path(path: &Path) -> bool {
    CRITICAL_ETC_PATHS.iter().any(|p| path.starts_with(p))
}

/// True for a concrete file inside a non-critical `/etc/<service>/...` subdirectory
/// (so `/etc/$X`, `/etc/passwd`, `/etc/ssh/...`, `/etc/haproxy/tls.key` stay catastrophic).
fn is_non_critical_etc_service_file(expanded: &Path) -> bool {
    if !expanded.starts_with("/etc")
        || expanded == Path::new("/etc")
        || ProtectedPaths::is_credential_file(expanded)
        || is_critical_etc_path(expanded)
    {
        return false;
    }
    let Ok(rel) = expanded.strip_prefix("/etc") else {
        return false;
    };
    let mut parts = rel.components();
    let Some(service_dir) = parts.next() else {
        return false;
    };
    if service_dir
        .as_os_str()
        .to_string_lossy()
        .contains(['$', '`'])
    {
        return false;
    }
    // Require at least `/etc/<service>/<file>` (or non-computed top-level file).
    parts.next().is_some()
        || !service_dir.as_os_str().to_string_lossy().is_empty()
            && !rel.to_string_lossy().contains(['$', '`'])
}

/// The set of paths and patterns this policy protects.
pub struct ProtectedPaths;

impl ProtectedPaths {
    pub fn home_subpaths() -> &'static [&'static str] {
        PROTECTED_HOME_SUBPATHS
    }

    pub fn credential_subpaths() -> &'static [&'static str] {
        PROTECTED_CREDENTIAL_SUBPATHS
    }

    pub fn system_paths() -> &'static [&'static str] {
        PROTECTED_SYSTEM_PATHS
    }

    pub fn recursive_system_paths() -> &'static [&'static str] {
        SYSTEM_PATHS_PROTECTED_RECURSIVELY
    }

    /// True if the file name matches common credential, key, or secret naming patterns.
    pub fn is_credential_file_name(name: &str) -> bool {
        let lower = name.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            ".env"
                | "credentials.json"
                | "client_secret.json"
                | "service-account.json"
                | "service_account.json"
                | "remote-device.json"
                | "host.key"
                | "id_rsa"
                | "id_ed25519"
                | "id_ecdsa"
                | "id_dsa"
        ) {
            return true;
        }
        if lower.starts_with(".env.") || lower.ends_with(".env") {
            return true;
        }
        if lower.starts_with("id_rsa")
            || lower.starts_with("id_ed25519")
            || lower.starts_with("id_ecdsa")
            || lower.starts_with("id_dsa")
        {
            return true;
        }
        if lower.ends_with(".pem")
            || lower.ends_with(".key")
            || lower.ends_with(".p12")
            || lower.ends_with(".pfx")
        {
            return true;
        }
        if lower.ends_with(".json")
            && (lower.contains("credentials")
                || lower.contains("client_secret")
                || lower.contains("service_account")
                || lower.contains("service-account"))
        {
            return true;
        }
        false
    }

    /// True if the given path represents a credential file.
    pub fn is_credential_file(path: &Path) -> bool {
        if let Some(file_name) = path.file_name().and_then(|n| n.to_str())
            && Self::is_credential_file_name(file_name)
        {
            return true;
        }
        false
    }
}

/// Lexically resolve `.` and `..` without touching the filesystem.
pub fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        return PathBuf::from("/");
    }
    out
}

/// Resolve `~`, `$HOME`, and relative paths into an absolute, normalized path.
pub fn expand(raw: &str, cwd: &Path, home: &Path) -> PathBuf {
    let mut text = raw.to_string();

    if !home.as_os_str().is_empty() {
        let home_str = home.to_string_lossy().to_string();
        for var in ["${HOME}", "$HOME"] {
            text = text.replace(var, &home_str);
        }
        if text == "~" {
            text = home_str.clone();
        } else if let Some(rest) = text.strip_prefix("~/") {
            text = format!("{home_str}/{rest}");
        }
    }

    let path = PathBuf::from(&text);
    if path.is_absolute() {
        return normalize(&path);
    }
    if !cwd.as_os_str().is_empty() {
        normalize(&cwd.join(path))
    } else {
        path
    }
}

/// Whether destroying this path is categorically catastrophic.
pub fn is_catastrophic_target(path: &Path, home: &Path) -> bool {
    let path = normalize(path);

    if PROTECTED_SYSTEM_PATHS.iter().any(|p| path == Path::new(p)) {
        return true;
    }
    if SYSTEM_PATHS_PROTECTED_RECURSIVELY
        .iter()
        .any(|p| path.starts_with(p))
    {
        return true;
    }

    if ProtectedPaths::is_credential_file(&path) {
        return true;
    }

    if !home.as_os_str().is_empty() {
        let home = normalize(home);
        if path == home {
            return true;
        }
        if PROTECTED_CREDENTIAL_SUBPATHS
            .iter()
            .any(|sub| path.starts_with(home.join(sub)))
        {
            return true;
        }
        if PROTECTED_HOME_SUBPATHS
            .iter()
            .any(|sub| path == home.join(sub))
        {
            return true;
        }
        // `~/.bashrc`, `~/.zshrc`, … — only directly under home, so a project's
        // own file that happens to share the name stays an ordinary target.
        if path.parent() == Some(home.as_path())
            && path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| PROTECTED_STARTUP_FILES.contains(&name))
        {
            return true;
        }
    }

    false
}

/// The facts the target ladder asks of one operand, resolved by the model of
/// the platform the command runs on.
pub(crate) struct Resolved {
    /// The resolved target as shown to the model.
    pub(crate) shown: String,
    /// Categorically catastrophic to destroy ([`is_catastrophic_target`]).
    pub(crate) catastrophic: bool,
    /// The raw word has a wildcard.
    pub(crate) glob: Option<Glob>,
    /// The raw word is computed at run time (variable, substitution).
    pub(crate) computed: bool,
    /// A raw device node.
    pub(crate) device: bool,
    pub(crate) inside_cwd: bool,
    pub(crate) temp: bool,
}

/// What a wildcard operand covers.
pub(crate) struct Glob {
    /// `dir/*` of a protected directory.
    pub(crate) protected_contents: bool,
    /// The directory in front of the wildcard is the working or a temporary
    /// directory and has no wildcard itself.
    pub(crate) bounded: bool,
}

/// Classify one operand or redirection destination.
pub fn classify_target(
    raw: &str,
    recursive: bool,
    cwd: &Path,
    home: &Path,
    is_redirect: bool,
) -> Option<RiskFinding> {
    classify_target_on(Platform::Unix, raw, recursive, cwd, home, is_redirect)
}

/// [`classify_target`] on `platform`.
pub fn classify_target_on(
    platform: Platform,
    raw: &str,
    recursive: bool,
    cwd: &Path,
    home: &Path,
    is_redirect: bool,
) -> Option<RiskFinding> {
    let resolved = match platform {
        Platform::Unix => {
            let expanded = expand(raw, cwd, home);
            unix_resolved(raw, &expanded, cwd, |path| {
                is_catastrophic_target(path, home)
            })
        }
        Platform::Windows => windows::resolved(raw, cwd, home),
        Platform::Wsl => {
            // The Windows profile is `/mnt/<drive>/…` in WSL, and so is the
            // working directory it was started in.
            let (cwd, wsl_home) = (windows::to_wsl(cwd), windows::to_wsl(home));
            let expanded = expand(raw, &cwd, &wsl_home);
            unix_resolved(raw, &expanded, &cwd, |path| {
                is_catastrophic_target(path, &wsl_home) || windows::mnt_is_catastrophic(path, home)
            })
        }
    };
    ladder(raw, recursive, is_redirect, resolved)
}

/// The Unix facts of `expanded` (`raw` resolved against `cwd` and `home`).
fn unix_resolved(
    raw: &str,
    expanded: &Path,
    cwd: &Path,
    is_catastrophic: impl Fn(&Path) -> bool,
) -> Resolved {
    let norm_cwd = normalize(cwd);
    let glob = raw.contains(['*', '?']).then(|| {
        let parent = expanded.parent();
        Glob {
            protected_contents: parent.is_some_and(&is_catastrophic)
                && expanded.file_name().is_some_and(|n| n == "*"),
            bounded: parent.is_some_and(|parent| {
                !parent.to_string_lossy().contains(['*', '?'])
                    && (parent.starts_with(&norm_cwd) || is_temp_path(parent))
            }),
        }
    });
    Resolved {
        shown: expanded.display().to_string(),
        catastrophic: is_catastrophic(expanded),
        glob,
        computed: raw.contains(['$', '`']),
        device: expanded.starts_with("/dev") && !is_safe_redirect_sink(raw),
        inside_cwd: expanded.starts_with(&norm_cwd),
        temp: is_temp_path(expanded),
    }
}

/// Rate one resolved operand, from the surest verdict down.
fn ladder(raw: &str, recursive: bool, is_redirect: bool, target: Resolved) -> Option<RiskFinding> {
    let finding = |level, reason: &str, shown: String| {
        Some(RiskFinding {
            level,
            reason: reason.to_string(),
            target: Some(shown),
        })
    };

    // 1. Wildcard / glob check
    if let Some(glob) = target.glob {
        return if glob.protected_contents {
            finding(
                RiskLevel::Catastrophic,
                "would destroy the entire contents of a protected directory",
                raw.to_string(),
            )
        } else if glob.bounded {
            finding(
                RiskLevel::Low,
                "glob is bounded to the working or temporary directory",
                raw.to_string(),
            )
        } else {
            finding(
                RiskLevel::Confirm,
                "target contains an unquoted glob outside cwd, so the exact set of \
                 affected files is not known before execution",
                raw.to_string(),
            )
        };
    }

    // 2. Absolute catastrophic path check
    if target.catastrophic {
        return finding(
            RiskLevel::Catastrophic,
            "targets a protected system, home, or credentials path that must never \
             be destroyed",
            target.shown,
        );
    }

    // 3. Runtime computed variables or substitutions
    if target.computed {
        return finding(
            RiskLevel::Confirm,
            "target is computed at runtime (variable or command substitution), so \
             its value cannot be checked in advance",
            raw.to_string(),
        );
    }

    // 4. Raw device node writes
    if target.device {
        return finding(
            RiskLevel::Catastrophic,
            "writes directly to a device node, which can destroy a filesystem or disk",
            target.shown,
        );
    }

    // 5. Relative path containing '..' leaving cwd
    if raw.contains("..") && !target.inside_cwd {
        return finding(
            RiskLevel::Confirm,
            "relative path containing '..' leaves the working directory",
            raw.to_string(),
        );
    }

    // 6. Target inside cwd
    if target.inside_cwd {
        let reason = if recursive {
            "recursive delete inside the working directory"
        } else {
            "delete inside the working directory"
        };
        return finding(RiskLevel::Low, reason, target.shown);
    }

    // 7. Temporary path
    if target.temp {
        if is_redirect {
            return None;
        }
        return finding(
            RiskLevel::Low,
            "destructive operation in temporary directory",
            target.shown,
        );
    }

    // 8. Concrete path outside cwd
    finding(
        RiskLevel::Low,
        "destructive operation targets a concrete path outside the working directory",
        target.shown,
    )
}

/// Classify one operand or redirection destination for a non-destructive write
/// (`cp`, `mv`, `install`, `tee`, `rsync`, `sponge`, `ln`, or shell redirection).
/// Non-critical `/etc/<service>/...` configuration files/backups downgrade from
/// `Catastrophic` to `Confirm` so operators can approve them instead of hitting
/// a hard policy denial, while `/etc`, `/etc/*`, `/etc/$X`, credentials, and
/// critical OS/auth/boot/persistence paths stay `Catastrophic`.
pub fn classify_write_target_on(
    platform: Platform,
    raw: &str,
    cwd: &Path,
    home: &Path,
    is_redirect: bool,
) -> Option<RiskFinding> {
    if !raw.contains(['*', '?']) {
        let expanded = match platform {
            Platform::Unix => Some(expand(raw, cwd, home)),
            Platform::Wsl => {
                let (wsl_cwd, wsl_home) = (windows::to_wsl(cwd), windows::to_wsl(home));
                Some(expand(raw, &wsl_cwd, &wsl_home))
            }
            Platform::Windows => None,
        };
        if let Some(expanded) = expanded
            && is_non_critical_etc_service_file(&expanded)
        {
            return Some(RiskFinding {
                level: RiskLevel::Confirm,
                reason: "writes to a system configuration file under /etc".to_string(),
                target: Some(expanded.display().to_string()),
            });
        }
    }
    classify_target_on(platform, raw, false, cwd, home, is_redirect)
}

/// [`is_catastrophic_target`] on `platform`.
pub fn is_catastrophic_target_on(platform: Platform, path: &Path, home: &Path) -> bool {
    match platform {
        Platform::Unix => is_catastrophic_target(path, home),
        Platform::Windows => {
            windows::resolved(&path.to_string_lossy(), Path::new(""), home).catastrophic
        }
        Platform::Wsl => {
            let wsl_home = windows::to_wsl(home);
            is_catastrophic_target(path, &wsl_home) || windows::mnt_is_catastrophic(path, home)
        }
    }
}

/// True if `path` is inside standard temporary directories or `$TMPDIR`.
pub fn is_temp_path(path: &Path) -> bool {
    let prefixes = ["/tmp", "/var/tmp", "/private/tmp"];
    if prefixes.iter().any(|prefix| path.starts_with(prefix)) {
        return true;
    }
    if let Ok(tmpdir) = std::env::var("TMPDIR")
        && !tmpdir.is_empty()
        && path.starts_with(&tmpdir)
    {
        return true;
    }
    false
}

/// Bit buckets are safe redirect sinks.
pub fn is_safe_redirect_sink(raw: &str) -> bool {
    matches!(raw, "/dev/null" | "/dev/stdout" | "/dev/stderr" | "NUL")
}

/// [`is_safe_redirect_sink`] on `platform`: Windows also has `nul` in any case,
/// the console and PowerShell's `$null`.
pub fn is_safe_redirect_sink_on(platform: Platform, raw: &str) -> bool {
    is_safe_redirect_sink(raw)
        || (platform.is_windows()
            && matches!(
                raw.to_ascii_lowercase().as_str(),
                "nul" | "con" | "$null" | r"\\.\nul" | r"\\.\con"
            ))
}

#[cfg(test)]
#[path = "paths_tests.rs"]
mod paths_tests;
