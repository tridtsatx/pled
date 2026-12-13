//! `SandboxPolicy` -> Seatbelt profile.
//!
//! Shape, in this order (in SBPL the last matching rule wins, so the denies come
//! last and beat every allow):
//!
//! ```text
//! (version 1) (deny default) + process/sysctl/mach basics          base_policy.sbpl
//! default: (allow file-read*) + cfprefs                            reads everywhere
//! strict:  (allow file-read* (subpath R0) ...)                     read_only + writable roots
//!          (allow file-read-metadata (path-ancestors R0)) ...      stat()/realpath() of parents
//! platform defaults (devices, ptys, dyld, a few system files)      read_only_platform_defaults.sbpl
//! (allow file-write* (subpath W0) ...)                             writable roots (tmp_dir included)
//! network: full = outbound+inbound+bind + system services; strict = named Unix sockets;
//!          allowlist also permits loopback:PORT + the proxy's Unix socket
//! (deny file-read* file-write* (subpath DR_i))                     denied_read
//! (deny network-outbound (remote unix-socket (subpath DR_i)))      a masked socket is not connectable
//! (deny file-write* (subpath DW_i))                                denied_write
//! (deny file-write-unlink (require-all (vnode-type DIRECTORY) (literal ANC_j)))
//! ```
//!
//! Every path reaches the profile as a `-DKEY=value` parameter and is referenced
//! as `(param "KEY")`, never spliced into the text: a path with a quote or a
//! parenthesis cannot break out of the profile.
//!
//! Differences from the Linux runner, all forced by the OS:
//! - there is no mount namespace, so a denied path *fails* (EPERM) instead of
//!   looking empty, and `/tmp` is the host's `/tmp` (read-only here; the private
//!   `tmp_dir` is writable and `TMPDIR` points at it). `default` also lets the
//!   user's system temp directory (`/var/folders/../T`) be written: Apple tools
//!   ignore `TMPDIR` and `mktemp` would fail otherwise;
//! - an absent protected path is denied too when its parent exists (Seatbelt
//!   matches paths, so creating it later is still refused); when the parent is
//!   absent as well (`.git/hooks` of a project without `.git`) it is left alone
//!   so `git init` works, as on Linux;
//! - there is no network namespace: `allowlist` allows loopback to one port only
//!   and the relay ([`NetBridge`](crate::NetBridge)) listens there.
//!
//! Changes against the ported Codex code: the policy model is pled's
//! ([`SandboxPolicy`]) rather than Codex's permission profiles; denies are
//! plain last-match rules instead of `require-not` inside each allow; the
//! platform defaults are trimmed (no blanket `/etc`, `/var/db`, Homebrew reads)
//! and no `/tmp` or `/var/tmp` write is granted; `network-bind` is allowed with
//! full network (dev servers). The allowlist adds a single loopback port and
//! the proxy socket to strict's preset and session CLI sockets.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use pled_harness_types::{NetworkPolicy, ReadScope, SandboxMode, SandboxPolicy};

use crate::fsresolve::resolve_path;

const BASE: &str = include_str!("sbpl/base_policy.sbpl");
const NETWORK: &str = include_str!("sbpl/network_policy.sbpl");
const PREFERENCES: &str = include_str!("sbpl/preferences_policy.sbpl");
const PLATFORM_DEFAULTS: &str = include_str!("sbpl/read_only_platform_defaults.sbpl");

/// How the command reaches the proxy under `network = allowlist`.
pub(crate) struct BridgeInput<'a> {
    /// The daemon proxy's unix socket.
    pub socket: &'a Path,
    /// The `pled` binary that runs `sandbox-bridge`.
    pub exe: &'a Path,
    /// Loopback port the relay listens on (and the only one the command may use).
    pub port: u16,
}

/// A finished profile: SBPL text plus the path parameters it refers to.
pub(crate) struct Profile {
    pub text: String,
    pub params: Vec<(String, PathBuf)>,
}

impl Profile {
    /// `sandbox-exec` arguments up to and including `--`.
    pub fn args(&self) -> Vec<OsString> {
        let mut args = vec![OsString::from("-p"), OsString::from(&self.text)];
        for (key, value) in &self.params {
            let mut arg = OsString::from(format!("-D{key}="));
            arg.push(value);
            args.push(arg);
        }
        args.push(OsString::from("--"));
        args
    }
}

/// `host_tmp` is the user's system temp directory (`confstr(_CS_DARWIN_USER_TEMP_DIR)`,
/// `/var/folders/../T`). Apple's own tools (`mktemp` without `-t`, `xcrun`)
/// ignore `TMPDIR` and write there, so `default` mode makes it writable; `strict`
/// never does.
pub(crate) fn build_profile(
    policy: &SandboxPolicy,
    bridge: Option<&BridgeInput<'_>>,
    host_tmp: Option<&Path>,
) -> Profile {
    build_profile_with_env(policy, bridge, host_tmp, |key| {
        std::env::var_os(key).map(PathBuf::from)
    })
}

pub(super) fn build_profile_with_env(
    policy: &SandboxPolicy,
    bridge: Option<&BridgeInput<'_>>,
    host_tmp: Option<&Path>,
    env: impl Fn(&str) -> Option<PathBuf>,
) -> Profile {
    let mut b = Builder::default();
    b.section(BASE);

    match policy.read_scope {
        ReadScope::Everywhere => {
            b.line("; reads: everywhere, secrets denied below");
            b.line("(allow file-read*)");
            b.section(PREFERENCES);
        }
        ReadScope::Listed => {
            b.line("; reads: the visible roots only");
            let mut keys = b.paths(
                "R",
                policy
                    .read_only_roots
                    .iter()
                    .filter(|root| Some(*root) != policy.daemon_socket.as_ref())
                    .chain(&policy.writable_roots),
            );
            b.allow_subpaths("file-read*", &keys);
            // Pin the daemon's resolved name, even if replaced before launch.
            // Neither file reads nor connect() should follow it into a subtree.
            if let Some(socket) = &policy.daemon_socket
                && crate::check::covering_root(
                    &policy.denied_read,
                    socket,
                    policy.case_insensitive_paths,
                )
                .is_none()
            {
                let key = b.allow_socket(socket.clone());
                b.line(&format!("(allow file-read* (literal (param \"{key}\")))"));
                keys.push(key);
            }
            // stat()/realpath() walk every parent; their names stay unlistable.
            for key in &keys {
                b.line(&format!(
                    "(allow file-read-metadata (path-ancestors (param \"{key}\")))"
                ));
            }
        }
    }
    b.section(PLATFORM_DEFAULTS);

    b.line("; writes");
    let mut keys = b.paths("W", policy.writable_roots.iter());
    if let Some(tmp) = host_tmp.filter(|_| match policy.mode {
        SandboxMode::Default => true,
        SandboxMode::Off | SandboxMode::Strict => false,
    }) {
        keys.push(b.path("W", tmp));
    }
    b.allow_subpaths("file-write*", &keys);

    if policy.mode == SandboxMode::Strict {
        preset_sockets(&mut b, policy, env);
    }
    network(&mut b, policy, bridge);
    denies(&mut b, policy);
    Profile {
        text: b.text,
        params: b.params,
    }
}

// Do not infer socket grants from read roots: a root may itself be a socket
// or become one between resolution and launch.
fn preset_sockets(b: &mut Builder, policy: &SandboxPolicy, env: impl Fn(&str) -> Option<PathBuf>) {
    use crate::defaults::{SOCKETS_AGENT, SOCKETS_DOCKER};

    let home = env("HOME");
    let runtime = env("XDG_RUNTIME_DIR").filter(|p| p.is_absolute());
    let mut allow = |path: &Path| {
        if path.is_absolute()
            && let Ok(socket) = path.canonicalize()
            && policy.read_only_roots.iter().any(|root| {
                crate::fsresolve::is_within(&socket, root, policy.case_insensitive_paths)
            })
            && !policy.denied_read.iter().any(|rule| {
                crate::fsresolve::is_within(&socket, rule, policy.case_insensitive_paths)
            })
        {
            // A literal socket rule cannot authorize children of a preset directory.
            b.allow_socket(socket);
        }
    };
    if let Some(agent) = env("SSH_AUTH_SOCK") {
        allow(&agent);
    }
    for group in [&SOCKETS_AGENT, &SOCKETS_DOCKER] {
        for entry in group.absolute {
            if let Some(relative) = entry.strip_prefix("~/") {
                if let Some(home) = &home {
                    allow(&home.join(relative));
                }
            } else {
                allow(Path::new(entry));
            }
        }
        if let Some(runtime) = &runtime {
            for name in group.runtime {
                allow(&runtime.join(name));
            }
        }
    }
}

fn network(b: &mut Builder, policy: &SandboxPolicy, bridge: Option<&BridgeInput<'_>>) {
    match &policy.network {
        NetworkPolicy::Full => {
            b.line("; network: open");
            b.line("(allow network-outbound)");
            b.line("(allow network-inbound)");
            b.line("(allow network-bind)");
            b.section(NETWORK);
        }
        NetworkPolicy::Blocked => b.line("; network: none"),
        NetworkPolicy::Allowlist(_) => {
            // No bridge: the caller refuses before getting here; nothing opens.
            let Some(bridge) = bridge else { return };
            let port = bridge.port;
            let exe = b.path("NET_EXE", bridge.exe);
            b.line("; network: the proxy relay on one loopback port, the proxy's socket");
            b.line(&format!(
                "(allow network-bind (local ip \"localhost:{port}\"))"
            ));
            b.line(&format!(
                "(allow network-inbound (local ip \"localhost:{port}\"))"
            ));
            b.line(&format!(
                "(allow network-outbound (remote ip \"localhost:{port}\"))"
            ));
            b.allow_socket(normalize(bridge.socket));
            b.line(&format!("(allow file-read* (subpath (param \"{exe}\")))"));
            // TLS validation of what the proxy tunnels still asks the system.
            b.section(NETWORK);
        }
    }
}

fn denies(b: &mut Builder, policy: &SandboxPolicy) {
    b.line("; denies beat every allow above");
    let sockets_reachable = match policy.network {
        NetworkPolicy::Full | NetworkPolicy::Allowlist(_) => true,
        NetworkPolicy::Blocked => false,
    };
    for path in &policy.denied_read {
        let key = b.path("DR", path);
        b.line(&format!(
            "(deny file-read* file-write* (subpath (param \"{key}\")))"
        ));
        // connect() to a unix socket is a network operation, not a file read.
        if sockets_reachable {
            b.line(&format!(
                "(deny network-outbound (remote unix-socket (subpath (param \"{key}\"))))"
            ));
        }
    }

    let mut ancestors = BTreeSet::new();
    for path in policy.denied_write.iter().filter(|p| protectable(p)) {
        let key = b.path("DW", path);
        b.line(&format!("(deny file-write* (subpath (param \"{key}\")))"));
        // Renaming an ancestor moves the protected entry out from under its
        // path rule; unlinking it (the source of a rename) is refused instead.
        let canonical = normalize(path);
        ancestors.extend(canonical.ancestors().skip(1).map(Path::to_path_buf));
    }
    for ancestor in ancestors {
        let key = b.path("ANC", &ancestor);
        b.line(&format!(
            "(deny file-write-unlink (require-all (vnode-type DIRECTORY) (literal (param \"{key}\"))))"
        ));
    }
}

/// Whether a `denied_write` entry gets a rule: it exists, or its parent does
/// (so it cannot be created behind the policy's back). An entry whose whole
/// parent is missing (`.git/hooks` without `.git`) is left alone so `git init`
/// still works.
fn protectable(path: &Path) -> bool {
    path.symlink_metadata().is_ok() || path.parent().is_some_and(Path::is_dir)
}

/// The path the kernel will match: symlinks of the existing prefix resolved
/// (`/tmp` -> `/private/tmp`, `/var` -> `/private/var`), a missing tail kept.
fn normalize(path: &Path) -> PathBuf {
    resolve_path(path).unwrap_or_else(|_| path.to_path_buf())
}

#[derive(Default)]
struct Builder {
    text: String,
    params: Vec<(String, PathBuf)>,
}

impl Builder {
    fn line(&mut self, line: &str) {
        self.text.push_str(line);
        self.text.push('\n');
    }

    fn section(&mut self, section: &str) {
        self.text.push_str(section);
        if !section.ends_with('\n') {
            self.text.push('\n');
        }
    }

    /// Register `path` (normalized) as a parameter; returns its key.
    fn path(&mut self, prefix: &str, path: &Path) -> String {
        let key = format!("{prefix}_{}", self.params.len());
        self.params.push((key.clone(), normalize(path)));
        key
    }

    fn paths<'a>(&mut self, prefix: &str, paths: impl Iterator<Item = &'a PathBuf>) -> Vec<String> {
        paths.map(|path| self.path(prefix, path)).collect()
    }

    fn allow_socket(&mut self, socket: PathBuf) -> String {
        let key = format!("NET_SOCKET_{}", self.params.len());
        self.params.push((key.clone(), socket));
        self.line(&format!(
            "(allow network-outbound (remote unix-socket (literal (param \"{key}\"))))"
        ));
        key
    }

    fn allow_subpaths(&mut self, operation: &str, keys: &[String]) {
        if keys.is_empty() {
            return;
        }
        let filters: Vec<String> = keys
            .iter()
            .map(|key| format!("(subpath (param \"{key}\"))"))
            .collect();
        self.line(&format!("(allow {operation} {})", filters.join(" ")));
    }
}

/// The smallest profile that still runs a binary: the base policy and reads.
pub(crate) fn probe_profile() -> String {
    format!("{BASE}\n(allow file-read*)\n")
}
