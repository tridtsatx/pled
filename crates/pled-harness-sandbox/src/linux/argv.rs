//! `SandboxPolicy` -> `bwrap` arguments.
//!
//! Layout, in this order (later mounts sit on top of earlier ones):
//!
//! ```text
//! --die-with-parent --new-session --unshare-pid --unshare-ipc --unshare-uts
//! --unshare-cgroup-try --cap-drop ALL [--unshare-net]
//! default: --ro-bind / /
//! strict:  [--tmpfs <home>] --ro-bind <read roots outside /tmp> --symlink <usr links>
//! --dev /dev --proc /proc --size N --tmpfs /tmp
//! strict:  --ro-bind <read roots below /tmp>
//! --bind <existing writable roots> (read-only under a write deny)
//! [--ro-bind <pled exe>, --bind <proxy socket>]     (allowlist bridge)
//! --ro-bind <write denies inside writable roots> themselves
//! denied_read: dir -> --tmpfs + --remount-ro, file -> --dev-bind /dev/null
//! --setenv TMPDIR/TMP/TEMP [proxy vars] --chdir <cwd> -- [bridge --] program args
//! ```
//!
//! `/tmp` is a size-capped tmpfs, never the host's; the session's private
//! `tmp_dir` is bound at its own path and `TMPDIR` points there. Missing roots
//! are skipped, never created.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use pled_harness_types::{NetworkPolicy, ReadScope, SandboxPolicy};

use crate::check::covering_root;
use crate::wrap::NetBridge;

/// Cap of the private `/tmp` tmpfs (RAM only once something is written).
const TMP_TMPFS_BYTES: u64 = 256 << 20;
/// Top-level names that are symlinks into `/usr` on merged-usr systems.
const ROOT_LINK_NAMES: &[&str] = &["bin", "sbin", "lib", "lib32", "lib64", "libx32"];

/// Everything the builder needs besides the policy.
pub(crate) struct ArgvInput<'a> {
    pub policy: &'a SandboxPolicy,
    pub cwd: &'a Path,
    /// The user's home, hidden behind a tmpfs in strict mode.
    pub home: Option<&'a Path>,
    /// `(link, target)` of the host's top-level symlinks, see [`host_root_links`].
    pub root_links: &'a [(PathBuf, PathBuf)],
    pub bridge: Option<&'a NetBridge>,
    pub program: &'a OsStr,
    pub args: &'a [OsString],
}

/// The host's `/bin`, `/lib`, ... when they are symlinks (strict mode recreates them).
pub(crate) fn host_root_links() -> Vec<(PathBuf, PathBuf)> {
    ROOT_LINK_NAMES
        .iter()
        .filter_map(|name| {
            let link = Path::new("/").join(name);
            std::fs::read_link(&link).ok().map(|target| (link, target))
        })
        .collect()
}

pub(crate) fn build_argv(input: &ArgvInput<'_>) -> Vec<OsString> {
    let policy = input.policy;
    let mut a = Args::default();
    a.flags(&[
        "--die-with-parent",
        "--new-session",
        "--unshare-pid",
        "--unshare-ipc",
        "--unshare-uts",
        "--unshare-cgroup-try",
    ]);
    a.flag("--cap-drop").flag("ALL");
    match policy.network {
        NetworkPolicy::Full => {}
        NetworkPolicy::Blocked | NetworkPolicy::Allowlist(_) => {
            a.flag("--unshare-net");
        }
    }

    let fold = policy.case_insensitive_paths;
    let readable = |path: &Path| covering_root(&policy.denied_read, path, fold).is_none();
    let tmp = Path::new("/tmp");
    // A broad bind (even `/`) must not replace the private /tmp, but its
    // explicitly granted children must be mounted on top of the tmpfs.
    let mount_reads = |a: &mut Args, below_tmp: bool| {
        for root in &policy.read_only_roots {
            if root != tmp && root.starts_with(tmp) == below_tmp && readable(root) && present(root)
            {
                a.mount("--ro-bind", root, root);
            }
        }
    };
    match policy.read_scope {
        ReadScope::Everywhere => {
            a.mount("--ro-bind", Path::new("/"), Path::new("/"));
        }
        ReadScope::Listed => {
            if let Some(home) = input.home {
                a.flag("--tmpfs").path(home);
            }
            mount_reads(&mut a, false);
            for (link, target) in input.root_links {
                a.flag("--symlink").path(target).path(link);
            }
        }
    }
    a.mount_dev_proc();
    a.flag("--size").flag(TMP_TMPFS_BYTES.to_string());
    a.flag("--tmpfs").path(tmp);
    if policy.read_scope == ReadScope::Listed {
        mount_reads(&mut a, true);
    }

    for root in &policy.writable_roots {
        if !readable(root) || !present(root) {
            continue;
        }
        let kind = if covering_root(&policy.denied_write, root, fold).is_some() {
            "--ro-bind"
        } else {
            "--bind"
        };
        a.mount(kind, root, root);
    }
    if let Some(bridge) = input.bridge {
        a.mount("--ro-bind", &bridge.exe, &bridge.exe);
        a.mount("--bind", &bridge.socket, &bridge.socket);
    }
    // Only carve out descendants of a bind. Binding a denied ancestor would
    // expose its ungranted siblings, including behind the private /tmp.
    let inside = |path: &Path, roots: &[PathBuf]| {
        path.parent()
            .is_some_and(|parent| covering_root(roots, parent, fold).is_some())
    };
    for path in &policy.denied_write {
        if !inside(path, &policy.writable_roots) || !readable(path) {
            continue;
        }
        if present(path) {
            a.mount("--ro-bind", path, path);
            continue;
        }
        // Stub missing git config/hooks read-only so nothing can plant them.
        match placeholder_kind(path) {
            Some(Placeholder::File) => a.mount("--dev-bind", Path::new("/dev/null"), path),
            Some(Placeholder::Dir) => {
                a.flag("--tmpfs").path(path);
                a.flag("--remount-ro").path(path);
            }
            None => {}
        }
    }
    for path in &policy.denied_read {
        let visible = policy.read_scope == ReadScope::Everywhere
            || inside(path, &policy.read_only_roots)
            || inside(path, &policy.writable_roots);
        if !visible || !present(path) {
            continue;
        }
        if path.is_dir() {
            a.flag("--tmpfs").path(path);
            a.flag("--remount-ro").path(path);
        } else {
            // `--dev-bind`: a plain bind is `nodev`, and reading the device would fail.
            a.mount("--dev-bind", Path::new("/dev/null"), path);
        }
    }

    for name in ["TMPDIR", "TMP", "TEMP"] {
        a.setenv(name, policy.tmp_dir.as_os_str());
    }
    if input.bridge.is_some() {
        for (name, value) in proxy_env(NetBridge::PORT) {
            a.setenv(name, OsStr::new(&value));
        }
    }
    a.flag("--chdir").path(input.cwd);
    a.flag("--");
    if let Some(bridge) = input.bridge {
        a.path(&bridge.exe).flag("sandbox-bridge");
        a.flag("--socket").path(&bridge.socket);
        a.flag("--port").flag(NetBridge::PORT.to_string());
        a.flag("--");
    }
    a.path(Path::new(input.program));
    a.0.extend(input.args.iter().cloned());
    a.0
}

enum Placeholder {
    File,
    Dir,
}

/// Which absent protected paths get a read-only stub: `config` and `hooks`
/// directly inside an existing `.git` directory — the two places where git
/// runs code named by the repository. The rest is safe without a stub:
/// `config.worktree` is read only when `.git/config` (itself read-only) enables
/// `extensions.worktreeConfig`, and a planted `.pled/sandbox.toml` cannot
/// widen anything without the user's approval of its exact content. A project
/// with no `.git` has nothing to protect until `git init` runs.
fn placeholder_kind(path: &Path) -> Option<Placeholder> {
    let parent = path.parent()?;
    if parent.file_name()? != ".git" || !parent.is_dir() {
        return None;
    }
    match path.file_name()?.to_str()? {
        "config" => Some(Placeholder::File),
        "hooks" => Some(Placeholder::Dir),
        _ => None,
    }
}

/// Proxy variables for a command whose only way out is the bridge.
pub(crate) fn proxy_env(port: u16) -> Vec<(&'static str, String)> {
    let url = format!("http://127.0.0.1:{port}");
    let no_proxy = "localhost,127.0.0.1,::1".to_owned();
    vec![
        ("HTTP_PROXY", url.clone()),
        ("HTTPS_PROXY", url.clone()),
        ("ALL_PROXY", url.clone()),
        ("http_proxy", url.clone()),
        ("https_proxy", url.clone()),
        ("all_proxy", url),
        ("NO_PROXY", no_proxy.clone()),
        ("no_proxy", no_proxy),
    ]
}

/// Whether bwrap can bind `path`: it exists, and is not a file deleted under a
/// lingering mount (`st_nlink` 0, as a replaced `/etc/ld.so.cache` can be),
/// which bwrap fails the whole run on.
fn present(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).is_ok_and(|meta| meta.nlink() > 0)
}

#[derive(Default)]
struct Args(Vec<OsString>);

impl Args {
    fn flag(&mut self, value: impl Into<OsString>) -> &mut Self {
        self.0.push(value.into());
        self
    }

    fn flags(&mut self, values: &[&str]) {
        self.0.extend(values.iter().map(OsString::from));
    }

    fn path(&mut self, path: &Path) -> &mut Self {
        self.0.push(path.as_os_str().to_owned());
        self
    }

    fn mount(&mut self, kind: &str, src: &Path, dest: &Path) {
        self.flag(kind).path(src).path(dest);
    }

    fn mount_dev_proc(&mut self) {
        self.flag("--dev").flag("/dev");
        self.flag("--proc").flag("/proc");
    }

    fn setenv(&mut self, name: &str, value: &OsStr) {
        self.flag("--setenv").flag(name).flag(value);
    }
}
