//! The built-in lists. Data only; selected per [`HostOs`] so all platforms'
//! lists are testable anywhere.
//!
//! Entries starting with `~/` are relative to the home directory; the rest are
//! absolute. Missing paths are fine: a deny entry for a directory that does not
//! exist yet still protects it once something creates it.

use crate::resolve::HostOs;

/// Credentials, key stores, password managers and browser profiles. Unreadable
/// and unwritable in `default` and `strict` mode; no allow overrides them.
const DENY_COMMON: &[&str] = &[
    "~/.ssh",
    "~/.gnupg",
    "~/.aws",
    "~/.azure",
    "~/.config/gcloud",
    "~/.kube",
    "~/.docker/config.json",
    "~/.netrc",
    "~/.git-credentials",
    "~/.vault-token",
    "~/.pypirc",
    "~/.cargo/credentials",
    "~/.cargo/credentials.toml",
    // Registry and forge tokens. The "npm / yarn / pnpm auth" and "GitHub CLI"
    // presets lift exactly these entries.
    "~/.npmrc",
    "~/.yarnrc",
    "~/.yarnrc.yml",
    "~/.config/pnpm/auth.ini",
    "~/.config/gh",
    // Password stores and keyrings.
    "~/.password-store",
    "~/.local/share/keyrings",
    "~/.local/share/kwalletd",
    "~/.config/1Password",
    "~/.config/Bitwarden",
    // Browser profiles (cookies, saved logins), native and packaged.
    "~/.mozilla",
    "~/.librewolf",
    "~/.config/google-chrome",
    "~/.config/chromium",
    "~/.config/BraveSoftware",
    "~/.config/microsoft-edge",
    "~/.config/vivaldi",
    "~/snap/firefox/common/.mozilla",
    "~/snap/chromium/common/chromium",
    "~/.var/app/org.mozilla.firefox",
    "~/.var/app/com.google.Chrome",
    "~/.var/app/org.chromium.Chromium",
];

/// Paths relative to the roaming and local Known Folders, which may be
/// redirected outside the user's profile.
pub(crate) const DENY_ROAMING: &[&str] = &[
    "Microsoft/Credentials",
    "Microsoft/Protect",
    "Microsoft/Crypto",
    "Microsoft/Vault",
    "Microsoft/Windows/PowerShell/PSReadLine",
    "gnupg",
    "gcloud",
    "NuGet/NuGet.Config",
    "Bitwarden",
    "1Password",
    "Mozilla/Firefox",
    "LibreWolf",
    "Opera Software",
];

pub(crate) const DENY_LOCAL: &[&str] = &[
    "Microsoft/Credentials",
    "Microsoft/Vault",
    "Microsoft/TokenBroker",
    "Microsoft/IdentityCache",
    "1Password",
    "Bitwarden",
    "Google/Chrome/User Data",
    "Chromium/User Data",
    "Microsoft/Edge/User Data",
    "BraveSoftware/Brave-Browser/User Data",
    "Vivaldi/User Data",
    "Mozilla/Firefox",
];

const DENY_MACOS: &[&str] = &[
    "~/Library/Keychains",
    "/Library/Keychains",
    "~/Library/Safari",
    "~/Library/Cookies",
    "~/Library/Application Support/Google/Chrome",
    "~/Library/Application Support/Firefox",
    "~/Library/Application Support/BraveSoftware",
    "~/Library/Application Support/Microsoft Edge",
    "~/Library/Application Support/Vivaldi",
    "~/Library/Application Support/Arc",
    "~/Library/Application Support/1Password",
];

/// Visible read-only in `strict` mode, Linux. `/opt` is left to `allow_read`.
const SYSTEM_READ_LINUX: &[&str] = &[
    "/usr",
    "/bin",
    "/sbin",
    "/lib",
    "/lib32",
    "/lib64",
    "/libx32",
    // The `/etc` subset a dynamic binary, DNS, TLS and git need — not the rest
    // (no `shadow`, `sudoers`, `ssh`, service configs).
    "/etc/alternatives",
    "/etc/ca-certificates",
    "/etc/ca-certificates.conf",
    "/etc/gai.conf",
    "/etc/gitconfig",
    "/etc/group",
    "/etc/host.conf",
    "/etc/hosts",
    "/etc/ld.so.cache",
    "/etc/ld.so.conf",
    "/etc/ld.so.conf.d",
    "/etc/localtime",
    "/etc/lsb-release",
    "/etc/mime.types",
    "/etc/nsswitch.conf",
    "/etc/os-release",
    "/etc/passwd",
    "/etc/pki",
    "/etc/protocols",
    "/etc/resolv.conf",
    "/etc/services",
    "/etc/shells",
    "/etc/ssl",
    "/etc/terminfo",
    "/etc/timezone",
];

/// Visible read-only in `strict` mode, macOS. `/etc` is a symlink into
/// `/private/etc`; resolution canonicalizes it. Homebrew (`/opt/homebrew`) is
/// left to `allow_read`.
const SYSTEM_READ_MACOS: &[&str] = &[
    "/usr",
    "/bin",
    "/sbin",
    "/System",
    "/Library/Apple",
    "/Library/Developer",
    "/Library/Frameworks",
    // `/usr/bin/git`, `cc`, `python3` are shims: they ask `xcrun`, which reads
    // the active developer directory (`xcode-select -p`) from here and runs the
    // tool from the full Xcode when that is the active one.
    "/private/var/select",
    "/Applications/Xcode.app",
    "/private/var/db/timezone",
    "/etc/gitconfig",
    "/etc/hosts",
    "/etc/localtime",
    "/etc/nsswitch.conf",
    "/etc/protocols",
    "/etc/resolv.conf",
    "/etc/services",
    "/etc/shells",
    "/etc/ssl",
    "/etc/passwd",
    "/etc/group",
];

/// Host sockets that hand out control of the machine, grouped by the preset
/// that lifts them. Masked like secrets: a command inside the sandbox sees an
/// empty file instead of the socket. `runtime` entries live in
/// `$XDG_RUNTIME_DIR` (absent variable: skipped).
pub(crate) struct SocketGroup {
    pub absolute: &'static [&'static str],
    pub runtime: &'static [&'static str],
}

/// Container engines (root-equivalent): `docker` preset.
pub(crate) const SOCKETS_DOCKER: SocketGroup = SocketGroup {
    absolute: &[
        "/run/docker.sock",
        "/var/run/docker.sock",
        "/run/podman/podman.sock",
        "/run/containerd/containerd.sock",
        "~/.docker/run/docker.sock",
        "~/.colima/default/docker.sock",
        "~/.rd/docker.sock",
    ],
    runtime: &["docker.sock", "docker", "podman", "containerd"],
};

/// Key agents and keyrings: `ssh_agent` preset. `$SSH_AUTH_SOCK` is added by
/// the resolver.
pub(crate) const SOCKETS_AGENT: SocketGroup = SocketGroup {
    absolute: &[],
    runtime: &["ssh-agent.socket", "gnupg", "keyring", "gcr"],
};

/// Message buses (they can start programs and reach the secret service): no
/// preset lifts them.
pub(crate) const SOCKETS_BUS: SocketGroup = SocketGroup {
    absolute: &["/run/dbus/system_bus_socket"],
    runtime: &["bus"],
};

/// Built-in secret deny-list for `os`.
pub fn builtin_deny_read(os: HostOs) -> impl Iterator<Item = &'static str> {
    let extra = match os {
        HostOs::Linux => &[][..],
        HostOs::Macos => DENY_MACOS,
        HostOs::Windows => &[
            "~/_netrc",
            "~/.git-credential-cache",
            "~/.config/git/credentials",
        ],
    };
    DENY_COMMON.iter().chain(extra).copied()
}

/// Built-in system read-only roots of `strict` mode for `os`.
pub fn system_read_roots(os: HostOs) -> &'static [&'static str] {
    match os {
        HostOs::Linux => SYSTEM_READ_LINUX,
        HostOs::Macos => SYSTEM_READ_MACOS,
        // System reads use Windows' existing Users ACLs, not extra file-tool grants.
        HostOs::Windows => &[],
    }
}

#[cfg(test)]
#[path = "defaults_tests.rs"]
mod defaults_tests;
